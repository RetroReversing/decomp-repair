//! Stage multiple float arithmetic call arguments (2 to 4) into distinct fresh `f32` locals right
//! before a call, and optionally pair that with staging a narrow `if (load == C)` guard load into
//! a local before the `if`.
//!
//! `float_value_stage` skips any call with more than one float arithmetic argument
//! (`staged.len() != 1`). Under IDO 7.1 NCC (`-O2 -mips2`), when a call takes two or more inline
//! `f32` arithmetic arguments (e.g. `func(a, b, 1000.0f - (x * 20.0f), 350.0f, 275.0f - (x * 10.0f))`),
//! staging only one argument can regress heavily (`75 -> 785` for the second alone, `75 -> 45` for
//! the first alone), while staging all of them into distinct `f32` locals lets `uopt` color them
//! into `$f2`/`$f12` and aligns downstream float temporaries (`75 -> 15`, eliminating all 11 float
//! register differences). When the call sits inside a simple `if (load == C)` guard whose narrow
//! load allocates `$t6` instead of `$v0`, also staging the guard load into a local before the `if`
//! closes the remaining register diffs (`15 -> 0`).
//!
//! Measured on `aero-fighters-assaul` `func_802B27D4` (`ido-7.1-ncc -O2 -mips2 -G 0 -non_shared
//! -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`, 41 insns): from the plain large-offset / struct
//! form (score 75), staging both float call arguments drops `75 -> 15`, and the combined child
//! that also stages the `if` guard load reaches `0` (byte-identical).

use super::csource::{blank, find, strip};
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, rstrip, slice, slice_from};
use super::{cs, rx, RustRepairMeta};
use crate::pyre::{Regex, DOTALL};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_call_args_multi_stage",
    families: &["float_call_args_multi_stage"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "float_call_args_multi_stage";
const LIMIT: usize = 8;

fn rxs(p: &str) -> Regex {
    rx(&[&cs(p)], DOTALL)
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn value(text: &[char]) -> bool {
    re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]\b")
        .search(text, 0)
        .is_some()
        && re(r"(?<=[\w\)\]])\s*(?:[*/+]|-(?!>))")
            .search(text, 0)
            .is_some()
        && re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?(?![\dfFeE.\w])|\b(?:double|f64)\b")
            .search(text, 0)
            .is_none()
        && !called(text)
        && re(r"\+\+|--|(?<![=!<>])=(?!=)|\?|,|&&|\|\|")
            .search(text, 0)
            .is_none()
}

fn called(text: &[char]) -> bool {
    re(r"(?<![\w.>])(?!(?:s8|u8|s16|u16|s32|u32|f32)\b)[A-Za-z_]\w*\s*\(")
        .search(text, 0)
        .is_some()
}

fn arguments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, start);
    for index in start..end {
        let c = clean[index];
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if !strip(slice(clean, begin, end)).is_empty() {
        spans.push((begin, end));
    }
    spans
}

#[derive(Clone)]
struct CallSite {
    stmt_start: usize,
    arg_spans: Vec<(usize, usize)>,
    indent: Option<Text>,
}

fn find_call_sites(clean: &[char], lo: usize, hi: usize) -> Vec<CallSite> {
    let statement = re(r"(?<=[;{}])([ \t\n]*)([^;{}]+);");
    let call_re = rxs(r"^([A-Za-z_]\w*)\s*\((.*)\)$");
    let assign = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    let mut out = vec![];
    for hit in finditer(&statement, clean, lo, hi) {
        let t = group(clean, &hit, 2);
        let base = hit[4].unwrap();
        let lead = group(clean, &hit, 1);
        let indent: Option<Text> = if lead.contains(&'\n') {
            Some(lead[lead.iter().rposition(|&c| c == '\n').unwrap() + 1..].to_vec())
        } else {
            None
        };
        let tr = rstrip(t);
        let Some(call) = call_re.match_at(tr, 0) else {
            continue;
        };
        let callee = group(tr, &call, 1);
        if ["if", "for", "while", "switch", "return", "sizeof"]
            .iter()
            .any(|k| callee == &cs(k)[..])
        {
            continue;
        }
        let inner = group(tr, &call, 2).to_vec();
        let spans = arguments(&inner, 0, inner.len());
        let args: Vec<&[char]> = spans.iter().map(|&(a, b)| &inner[a..b]).collect();
        let staged: Vec<usize> = (0..args.len()).filter(|&i| value(args[i])).collect();
        if staged.len() < 2 || staged.len() > 4 {
            continue;
        }
        if args
            .iter()
            .enumerate()
            .any(|(i, a)| !staged.contains(&i) && (called(a) || assign.search(a, 0).is_some()))
        {
            continue;
        }
        let arg_base = base + call[4].unwrap();
        let mut arg_spans = vec![];
        for idx in staged {
            let (mut start, mut end) = spans[idx];
            let arg = args[idx];
            start += arg.len() - lstrip(arg).len();
            end -= arg.len() - rstrip(arg).len();
            arg_spans.push((arg_base + start, arg_base + end));
        }
        out.push(CallSite {
            stmt_start: base,
            arg_spans,
            indent,
        });
        if out.len() >= 4 {
            break;
        }
    }
    out
}

fn fresh_name(source: &[char], base: &str, used: &[String]) -> String {
    let mut name = base.to_string();
    let mut n = 2usize;
    while used.contains(&name)
        || re(&format!(r"\b{name}\b")).search(source, 0).is_some()
    {
        name = format!("{base}_{n}");
        n += 1;
    }
    name
}

fn apply_call_stage(
    source: &[char],
    opening: usize,
    site: &CallSite,
    locals: &[String],
) -> Text {
    let gap: Text = match &site.indent {
        Some(i) => {
            let mut g = cs("\n");
            g.extend_from_slice(i);
            g
        }
        None => cs(" "),
    };

    // Build assignments before the call and replace each staged arg span in the call.
    let mut prefix = Vec::new();
    for (loc, &(lo, hi)) in locals.iter().zip(site.arg_spans.iter()) {
        prefix.extend(cs(loc));
        prefix.extend(cs(" = "));
        prefix.extend_from_slice(slice(source, lo, hi));
        prefix.push(';');
        prefix.extend_from_slice(&gap);
    }

    let mut replaced_call = Vec::new();
    let mut cursor = site.stmt_start;
    for (loc, &(lo, hi)) in locals.iter().zip(site.arg_spans.iter()) {
        replaced_call.extend_from_slice(slice(source, cursor, lo));
        replaced_call.extend(cs(loc));
        cursor = hi;
    }

    let mut body = slice(source, 0, site.stmt_start).to_vec();
    body.extend(prefix);
    body.extend(replaced_call);
    body.extend_from_slice(slice_from(source, cursor));

    let mut decls = Vec::new();
    for loc in locals {
        decls.extend(cs("\n    f32 "));
        decls.extend(cs(loc));
        decls.push(';');
    }

    let mut out = slice(&body, 0, opening + 1).to_vec();
    out.extend(decls);
    out.extend_from_slice(slice_from(&body, opening + 1));
    out
}

/// Find an immediately enclosing `if (<lhs> == <rhs>)` (or `!=`) whose `{` contains `stmt_start`,
/// returning `(if_start, indent, lhs_lo, lhs_hi, local_type)`.
fn enclosing_if_guard(
    clean: &[char],
    opening: usize,
    stmt_start: usize,
) -> Option<(usize, Option<Text>, usize, usize, &'static str)> {
    let if_re = re(r"\bif\s*\(");
    let mut best = None;
    for m in finditer(&if_re, clean, opening + 1, stmt_start) {
        let if_pos = m[0].unwrap();
        let paren_open = m[1].unwrap() - 1;
        let Some(paren_close) = close_paren(clean, paren_open) else {
            continue;
        };
        let mut brace = paren_close;
        while brace < stmt_start && clean[brace].is_whitespace() {
            brace += 1;
        }
        if brace >= stmt_start || clean[brace] != '{' {
            continue;
        }
        // Check that `brace` has not closed before `stmt_start`.
        let mut depth = 0i64;
        let mut closed_early = false;
        for &c in &clean[brace..stmt_start] {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    closed_early = true;
                    break;
                }
            }
        }
        if closed_early || depth != 1 {
            continue;
        }
        best = Some((if_pos, paren_open + 1, paren_close - 1));
    }
    let (if_pos, cond_lo, cond_hi) = best?;
    let cond = slice(clean, cond_lo, cond_hi);
    if re(r"&&|\|\||\?|,|\+\+|--|(?<![=!<>])=(?!=)")
        .search(cond, 0)
        .is_some()
    {
        return None;
    }
    let cmp_re = rxs(r"^\s*(.+?)\s*(?:==|!=)\s*([^=!<>]+?)\s*$");
    let m = cmp_re.match_at(cond, 0)?;
    let lhs_lo = cond_lo + m[2].unwrap();
    let lhs_hi = cond_lo + m[3].unwrap();
    let lhs = strip(slice(clean, lhs_lo, lhs_hi));
    if lhs.is_empty() || called(lhs) {
        return None;
    }

    // Only stage memory-load conditions (explicit deref, M2C_FIELD, or struct/array field).
    let lhs_str = st(lhs);
    let ty = if re(r"^\*\s*\(\s*u8\s*\*").search(lhs, 0).is_some()
        || lhs_str.contains(", u8 *,")
        || lhs_str.contains(",u8*,")
    {
        "u8"
    } else if re(r"^\*\s*\(\s*s8\s*\*").search(lhs, 0).is_some()
        || lhs_str.contains(", s8 *,")
    {
        "s8"
    } else if re(r"^\*\s*\(\s*u16\s*\*").search(lhs, 0).is_some()
        || lhs_str.contains(", u16 *,")
    {
        "u16"
    } else if re(r"^\*\s*\(\s*s16\s*\*").search(lhs, 0).is_some()
        || lhs_str.contains(", s16 *,")
    {
        "s16"
    } else if lhs_str.contains("->") || lhs_str.contains('[') {
        "s32"
    } else {
        return None;
    };

    // Determine indentation of the `if` line.
    let mut line_start = if_pos;
    while line_start > opening && clean[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let lead = slice(clean, line_start, if_pos);
    let indent = if lead.iter().all(|&c| c == ' ' || c == '\t') {
        Some(lead.to_vec())
    } else {
        None
    };

    Some((if_pos, indent, lhs_lo, lhs_hi, ty))
}

fn apply_cond_stage(
    source: &[char],
    opening: usize,
    if_pos: usize,
    indent: &Option<Text>,
    lhs_lo: usize,
    lhs_hi: usize,
    ty: &str,
    local: &str,
) -> Text {
    let gap: Text = match indent {
        Some(i) => {
            let mut g = cs("\n");
            g.extend_from_slice(i);
            g
        }
        None => cs(" "),
    };

    let mut body = slice(source, 0, if_pos).to_vec();
    body.extend(cs(local));
    body.extend(cs(" = "));
    body.extend_from_slice(slice(source, lhs_lo, lhs_hi));
    body.push(';');
    body.extend_from_slice(&gap);
    body.extend_from_slice(slice(source, if_pos, lhs_lo));
    body.extend(cs(local));
    body.extend_from_slice(slice_from(source, lhs_hi));

    let mut out = slice(&body, 0, opening + 1).to_vec();
    out.extend(cs("\n    "));
    out.extend(cs(ty));
    out.push(' ');
    out.extend(cs(local));
    out.push(';');
    out.extend_from_slice(slice_from(&body, opening + 1));
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else {
        return vec![];
    };
    let body = slice(&clean, span.0, span.1);
    if re(r"\b(?:volatile|asm|__asm__)\b")
        .search(body, 0)
        .is_some()
        || re(r"\bf32\b").search(source, 0).is_none()
    {
        return vec![];
    }

    let sites = find_call_sites(&clean, opening, span.1);
    if sites.is_empty() {
        return vec![];
    }

    let mut out: Vec<Text> = vec![];
    for site in &sites {
        let mut used: Vec<String> = vec![];
        let mut locals = Vec::with_capacity(site.arg_spans.len());
        for i in 0..site.arg_spans.len() {
            let loc = fresh_name(source, &format!("staged_farg{i}"), &used);
            used.push(loc.clone());
            locals.push(loc);
        }

        let staged_only = apply_call_stage(source, opening, site, &locals);
        if staged_only != source && !out.contains(&staged_only) {
            out.push(staged_only);
        }

        if let Some((if_pos, indent, lhs_lo, lhs_hi, ty)) =
            enclosing_if_guard(&clean, opening, site.stmt_start)
        {
            let cond_loc = fresh_name(source, "staged_cond", &used);
            // Apply call-arg staging first (higher offsets), then condition staging (lower offsets),
            // adjusting only `opening` is unchanged for `if_pos` before the call.
            // Easiest: re-run on `source` by applying call stage to the tail after `lhs_hi`?
            // No: since `opening < if_pos < lhs_lo < lhs_hi < site.stmt_start`, we can apply
            // call staging at `site.stmt_start` first (which shifts nothing before `site.stmt_start`
            // except the declaration inserted at `opening + 1`!), so let's insert declarations once.
            let combined = apply_combined(
                source,
                opening,
                if_pos,
                &indent,
                lhs_lo,
                lhs_hi,
                ty,
                &cond_loc,
                site,
                &locals,
            );
            if combined != source && !out.contains(&combined) {
                out.push(combined);
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }

    out.into_iter()
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn apply_combined(
    source: &[char],
    opening: usize,
    if_pos: usize,
    if_indent: &Option<Text>,
    lhs_lo: usize,
    lhs_hi: usize,
    cond_ty: &str,
    cond_loc: &str,
    site: &CallSite,
    farg_locals: &[String],
) -> Text {
    // 1. Replace call site (all offsets >= site.stmt_start > lhs_hi).
    let call_gap: Text = match &site.indent {
        Some(i) => {
            let mut g = cs("\n");
            g.extend_from_slice(i);
            g
        }
        None => cs(" "),
    };
    let mut call_prefix = Vec::new();
    for (loc, &(lo, hi)) in farg_locals.iter().zip(site.arg_spans.iter()) {
        call_prefix.extend(cs(loc));
        call_prefix.extend(cs(" = "));
        call_prefix.extend_from_slice(slice(source, lo, hi));
        call_prefix.push(';');
        call_prefix.extend_from_slice(&call_gap);
    }
    let mut replaced_call = Vec::new();
    let mut cursor = site.stmt_start;
    for (loc, &(lo, hi)) in farg_locals.iter().zip(site.arg_spans.iter()) {
        replaced_call.extend_from_slice(slice(source, cursor, lo));
        replaced_call.extend(cs(loc));
        cursor = hi;
    }
    let mut step1 = slice(source, 0, site.stmt_start).to_vec();
    step1.extend(call_prefix);
    step1.extend(replaced_call);
    step1.extend_from_slice(slice_from(source, cursor));

    // 2. Stage condition load (offsets < site.stmt_start are unchanged in step1).
    let step2 = apply_cond_stage(&step1, opening, if_pos, if_indent, lhs_lo, lhs_hi, cond_ty, cond_loc);

    // 3. Insert f32 declarations right after `opening + 1`.
    let mut decls = Vec::new();
    for loc in farg_locals {
        decls.extend(cs("\n    f32 "));
        decls.extend(cs(loc));
        decls.push(';');
    }
    let mut out = slice(&step2, 0, opening + 1).to_vec();
    out.extend(decls);
    out.extend_from_slice(slice_from(&step2, opening + 1));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_call_args_multi_stage.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| st(&t))
            .collect()
    }

    #[test]
    fn stages_multiple_float_call_args_and_guard_load() {
        let src = "\
void func_802AFEF0(u8 *, s32, f32, f32, f32);

void func_802B27D4(u8 *arg0, f32 arg1) {
    if (*(u8 *)(arg0 + 0xEDB6) == 1) {
        func_802AFEF0(*(u8 **)(arg0 + 0x14), (s32)(arg0 + 0x70), 1000.0f - (*(f32 *)(arg0 + 0xEDB8) * 20.0f), 350.0f, 275.0f - (*(f32 *)(arg0 + 0xEDB8) * 10.0f));
    }
    *(f32 *)(arg0 + 0xEDB8) += arg1;
}
";
        let out = run(src, "func_802B27D4");
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("f32 staged_farg0;"), "{}", out[0]);
        assert!(out[0].contains("f32 staged_farg1;"), "{}", out[0]);
        assert!(
            out[0].contains("staged_farg0 = 1000.0f - (*(f32 *)(arg0 + 0xEDB8) * 20.0f);"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("staged_farg1 = 275.0f - (*(f32 *)(arg0 + 0xEDB8) * 10.0f);"),
            "{}",
            out[0]
        );
        assert!(
            out[0].contains("func_802AFEF0(*(u8 **)(arg0 + 0x14), (s32)(arg0 + 0x70), staged_farg0, 350.0f, staged_farg1);"),
            "{}",
            out[0]
        );
        // Combined child also stages the u8 guard load.
        assert!(out[1].contains("u8 staged_cond;"), "{}", out[1]);
        assert!(
            out[1].contains("staged_cond = *(u8 *)(arg0 + 0xEDB6);\n    if (staged_cond == 1)"),
            "{}",
            out[1]
        );
        assert!(
            out[1].contains("func_802AFEF0(*(u8 **)(arg0 + 0x14), (s32)(arg0 + 0x70), staged_farg0, 350.0f, staged_farg1);"),
            "{}",
            out[1]
        );
    }

    #[test]
    fn skips_single_float_arg_calls() {
        let src = "\
void g(f32);
void f(f32 x) {
    g(x * 2.0f);
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn skips_calls_with_side_effects_in_other_args() {
        let src = "\
f32 h(void);
void g(f32, f32, f32);
void f(f32 x) {
    g(h(), x * 2.0f, x * 3.0f);
}
";
        assert!(run(src, "f").is_empty());
    }
}
