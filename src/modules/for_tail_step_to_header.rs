//! Rust-only repair: a plain step statement at the tail of a `for` loop body (`y -= 0x12;`) hoisted into the `for`
//! header's increment expression (`for (i = 2; i < 4; y -= 0x12, i++)` and `for (i = 2; i < 4; i++, y -= 0x12)`).
//!
//! Under IDO 7.1 `-O2`, a user variable stepped at the end of a `for` loop body emits its `addiu` *after* the compiler's
//! synthetic induction variables (`$s7 += 0x14`, `$fp += 0x14`), whereas placing the step in the `for` header's
//! increment clause before `i++` emits `addiu $s3, $s3, -0x12` *before* the synthetic IVs.
//!
//! Case: a 132-instruction N64 menu renderer (`ido-7.1 -O2 -mips2 -G 0`), where moving `y -= 0x12;` into the `for`
//! header before `i++` on both outer loops fixed the tail increment order of both loops to byte-identical (0).
//! When a function has multiple matching `for` loops, the module also emits combined variants moving all of them at once.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, close_paren, finditer, group, lstrip, re, slice_from, Edit};
use super::{cs, escape, RustRepairMeta};
use crate::scan::top_pieces;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_tail_step_to_header",
    families: &["for_tail_step_to_header"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "for_tail_step_to_header";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";

struct Site {
    /// Span of the `for` header's 3rd (step) expression inside `source` (excluding leading spaces).
    step_start: usize,
    step_end: usize,
    /// Span of the trailing step statement inside `source` (including its leading whitespace/newline).
    stmt_start: usize,
    stmt_end: usize,
    /// Trimmed header step expression.
    header_step: Text,
    /// Trimmed tail step expression (without trailing `;`).
    tail_step: Text,
}

fn step_target(step: &[char]) -> Option<Text> {
    let full = re(&format!(
        r"(?:\s*(?:(?:\+\+|--)\s*({ID})|({ID})\s*(?:\+\+|--)|({ID})\s*(?:[-+|&^]=|<<=|>>=)\s*[\w.\->\[\]]+|({ID})\s*=\s*\4\s*[-+]\s*[\w.\->\[\]]+)\s*)\Z"
    ));
    let m = full.match_at(step, 0)?;
    for k in 1..=4 {
        if m[2 * k].is_some() {
            return Some(group(step, &m, k).to_vec());
        }
    }
    None
}

fn reads_other(step: &[char], other: &[char]) -> bool {
    let lead = re(r"^\s*[^\s=+\-|&^<>]*")
        .search(step, 0)
        .and_then(|m| m[1])
        .unwrap_or(0);
    let rest = slice_from(step, lead);
    let pat: String = escape(other).iter().collect();
    re(&format!(r"(?<![\w.>]){pat}\b")).search(rest, 0).is_some()
}

fn find_tail_stmt(clean: &[char], body_open: usize, body_close: usize) -> Option<(usize, usize, usize)> {
    // Walk back from `body_close - 1` skipping whitespace; must end at `;`.
    let mut end = body_close.checked_sub(1)?;
    while end > body_open && clean[end].is_whitespace() {
        end -= 1;
    }
    if end <= body_open || clean[end] != ';' {
        return None;
    }
    let semi = end;
    let mut i = semi;
    let mut depth = 0usize;
    while i > body_open + 1 {
        i -= 1;
        match clean[i] {
            ')' | ']' => depth += 1,
            '(' | '[' => {
                depth = depth.checked_sub(1)?;
            }
            ';' | '{' | '}' | ':' if depth == 0 => {
                let stmt_content_start = i + 1;
                return Some((stmt_content_start, semi, semi + 1));
            }
            _ => {}
        }
    }
    None
}

fn make_edits(sites: &[&Site], before: bool) -> Vec<Edit> {
    let mut edits: Vec<Edit> = Vec::with_capacity(sites.len() * 2);
    for site in sites {
        let mut combined: Text = if before {
            site.tail_step.clone()
        } else {
            site.header_step.clone()
        };
        combined.extend(cs(", "));
        if before {
            combined.extend_from_slice(&site.header_step);
        } else {
            combined.extend_from_slice(&site.tail_step);
        }
        edits.push((site.step_start, site.step_end, combined));
        edits.push((site.stmt_start, site.stmt_end, vec![]));
    }
    edits
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut sites: Vec<Site> = vec![];

    for hit in finditer(&re(r"\bfor\s*\("), clean, part.opening + 1, part.end - 1) {
        let hit_end = hit[1].unwrap();
        let Some(paren_end) = close_paren(clean, hit_end - 1).filter(|&e| e != 0 && e <= part.end)
        else {
            continue;
        };
        let header = &clean[hit_end..paren_end - 1];
        let Some(parts) = top_pieces(header, &[';'], 4) else {
            continue;
        };
        if parts.len() != 3 {
            continue;
        }
        let header_step_trimmed = strip(&parts[2]);
        if header_step_trimmed.is_empty() {
            continue;
        }
        // Only handle a single simple step in the header so we don't duplicate for_step_order.
        let Some(header_target) = step_target(header_step_trimmed) else {
            continue;
        };

        // Locate `{` of the `for` body.
        let mut brace = paren_end;
        while brace < part.end && clean[brace].is_whitespace() {
            brace += 1;
        }
        if clean.get(brace) != Some(&'{') {
            continue;
        }
        let Some(brace_end) = close(clean, brace, '{', '}').filter(|&e| e != 0 && e <= part.end) else {
            continue;
        };
        // Moving a tail statement into the `for` header changes behaviour if the body has `continue`.
        let body = &clean[brace + 1..brace_end - 1];
        if re(r"\bcontinue\b").search(body, 0).is_some() {
            continue;
        }

        let Some((raw_stmt_start, semi, stmt_end)) = find_tail_stmt(clean, brace, brace_end - 1)
        else {
            continue;
        };
        let tail_expr = strip(&clean[raw_stmt_start..semi]);
        let Some(tail_target) = step_target(tail_expr) else {
            continue;
        };
        if tail_target == header_target {
            continue;
        }
        if reads_other(header_step_trimmed, &tail_target)
            || reads_other(tail_expr, &header_target)
        {
            continue;
        }

        // Exact offset of the 3rd header part in `source`.
        let step_part_offset = hit_end + parts[0].len() + 1 + parts[1].len() + 1;
        let lead_len = parts[2].len() - lstrip(&parts[2]).len();
        let step_start = step_part_offset + lead_len;
        let step_end = step_start + header_step_trimmed.len();

        sites.push(Site {
            step_start,
            step_end,
            stmt_start: raw_stmt_start,
            stmt_end,
            header_step: header_step_trimmed.to_vec(),
            tail_step: tail_expr.to_vec(),
        });
    }

    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<(String, Text)> = vec![];
    let mut push = |text: Text| {
        if text != source && !out.iter().any(|(_, o)| *o == text) && out.len() < LIMIT {
            out.push((FAMILY.to_string(), text));
        }
    };

    // Combined variants first when multiple loops match (common in paired-loop functions).
    if sites.len() >= 2 {
        let refs: Vec<&Site> = sites.iter().collect();
        push(edit(source, &make_edits(&refs, true)));
        push(edit(source, &make_edits(&refs, false)));
    }
    for site in &sites {
        push(edit(source, &make_edits(&[site], true)));
        push(edit(source, &make_edits(&[site], false)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "for_tail_step_to_header.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 {
                return Some("ni".into());
            }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else {
                return Some("ni".into());
            };
            if let Some(h) = a.get(2) {
                if str_arg(h, ffi).is_none() {
                    return Some("ni".into());
                }
            }
            Some(list(&variants(&source, &fname), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, name: &str) -> Vec<String> {
        variants(&cs(source), &cs(name))
            .into_iter()
            .map(|(_, t)| t.into_iter().collect())
            .collect()
    }

    #[test]
    fn hoists_single_tail_step_before_and_after() {
        let src = "\
void draw(void) {
    s32 i, y;
    y = 0x7E;
    for (i = 2; i < 4; i++) {
        foo(i, y);
        y -= 0x12;
    }
}
";
        let got = run(src, "draw");
        assert_eq!(got.len(), 2);
        assert!(got[0].contains("for (i = 2; i < 4; y -= 0x12, i++)"));
        assert!(!got[0].contains("y -= 0x12;"));
        assert!(got[1].contains("for (i = 2; i < 4; i++, y -= 0x12)"));
        assert!(!got[1].contains("y -= 0x12;"));
    }

    #[test]
    fn emits_combined_variant_for_two_loops() {
        let src = "\
void draw(void) {
    s32 i, y;
    y = 0x7E;
    for (i = 2; i < 4; i++) {
        foo(i, y);
        y -= 0x12;
    }
    y = 0xA2;
    for (i = 0; i < 5; i++) {
        bar(i, y);
        y -= 0x12;
    }
}
";
        let got = run(src, "draw");
        assert!(got[0].contains("for (i = 2; i < 4; y -= 0x12, i++)"));
        assert!(got[0].contains("for (i = 0; i < 5; y -= 0x12, i++)"));
        assert!(!got[0].contains("y -= 0x12;"));
    }

    #[test]
    fn skips_loop_with_continue_or_same_target() {
        let with_continue = "\
void f(void) {
    s32 i, y = 0;
    for (i = 0; i < 4; i++) {
        if (i == 2) continue;
        y -= 1;
    }
}
";
        assert!(run(with_continue, "f").is_empty());

        let same_var = "\
void g(void) {
    s32 i;
    for (i = 0; i < 4; i++) {
        foo(i);
        i += 1;
    }
}
";
        assert!(run(same_var, "g").is_empty());
    }
}
