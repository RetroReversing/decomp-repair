//! Rust-only repair: sink the trailing `return R1;` of an `if` block past an
//! `else { return R2; }` block:
//!
//! ```c
//! if (C) {
//!     BODY
//!     return R1;
//! }
//! return R2;
//! ```
//! (or `if (C) { BODY return R1; } else { return R2; }`) becomes:
//! ```c
//! if (C) {
//!     BODY
//! } else {
//!     return R2;
//! }
//! return R1;
//! ```
//!
//! Under IDO 7.1 `-O2`, moving `return R1;` after `else { return R2; }` changes
//! basic-block layout so `else { return R2; }` emits `b .L_epilogue; move $v0, $zero`
//! directly before the epilogue and `uopt`/`ugen` hoists `addiu $v0, $zero, R1`
//! before an inner comparison branch (`c.lt.s; bc1f .L_epilogue`).
//!
//! Verified on `aero-fighters-assaul` `func_803030A8` (80 -> 0 under `ido-7.1 -O2`).

use super::c_scan::{close, enclosing_block, normal};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, rstrip};
use super::wave3_m_util::{grp, span};
use super::{cs, RustRepairMeta};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "if_tail_return_past_else";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const DECL_RE: &str = r"^\s*(?:unsigned|signed|const|static|register|volatile|struct\s+\w+|union\s+\w+|enum\s+\w+|char|short|int|long|float|double|void|[su](?:8|16|32|64)|f(?:32|64))\b[^;=()]*[;=]";

fn brace_depth(text: &[char]) -> usize {
    let mut depth = 0usize;
    for &c in text {
        match c {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

/// Find a top-level `return <expr>;` at the very end of `text` (only whitespace
/// after `;`, brace depth 0 at `return`, and preceded by `;`, `}`, `:`, or start).
/// Returns `(start_offset, normalized_expr, raw_return_stmt_trimmed)`.
fn trailing_return(clean: &[char], raw: &[char]) -> Option<(usize, Text, Text)> {
    let ret = re(r"\breturn\s+([^;{}]+?)\s*;");
    for hit in finditer(&ret, clean, 0, clean.len()) {
        let (hs, he) = span(&hit, 0);
        if clean[he..].iter().any(|&c| !py_isspace(c)) {
            continue;
        }
        if brace_depth(&clean[..hs]) != 0 {
            continue;
        }
        let before = rstrip(&clean[..hs]);
        let ok = match before.last() {
            None => true,
            Some(&l) => ";{}:".contains(l) && !before.ends_with(&['e', 'l', 's', 'e']),
        };
        if !ok {
            continue;
        }
        let expr = normal(grp(clean, &hit, 1)?);
        let stmt = raw[hs..he].to_vec();
        return Some((hs, expr, stmt));
    }
    None
}

/// Parse `only` a `return <expr>;` statement (ignoring surrounding whitespace).
fn only_return(clean: &[char], raw: &[char]) -> Option<(Text, Text)> {
    let (hs, expr, stmt) = trailing_return(clean, raw)?;
    if clean[..hs].iter().any(|&c| !py_isspace(c)) {
        return None;
    }
    Some((expr, stmt))
}

fn has_identifier(expr: &[char]) -> bool {
    let ident = re(r"[A-Za-z_]\w*");
    // Numeric literals like 0xFF have 'x'/'F' after a digit; check word-initial alpha/underscore.
    for hit in finditer(&ident, expr, 0, expr.len()) {
        let s = hit[0].unwrap();
        if s == 0 || !expr[s - 1].is_ascii_alphanumeric() {
            return true;
        }
    }
    false
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let low = part.opening + 1;
    let high = part.end;

    let if_ = re(r"\bif\s*\(");
    let else_end = re(r"\belse\s*$");
    let blk = re(r"\s*\{");
    let else_blk = re(r"\s*else\s*\{");
    let decl_re = re_m(DECL_RE);

    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&if_, clean, low, high) {
        let (hs, he) = span(&hit, 0);
        if else_end.search(&clean[..hs], 0).is_some() {
            continue;
        }
        let opening = he - 1;
        let Some(closing) = close(clean, opening as isize, &['('], &[')']).filter(|&c| c >= 0) else {
            continue;
        };
        let closing = closing as usize;
        let Some(block) = blk.match_at(&clean[closing + 1..], 0) else {
            continue;
        };
        let body_open = closing + 1 + block[1].unwrap() - 1;
        let Some(bc) = close(clean, body_open as isize, &['{'], &['}']).filter(|&c| c >= 0) else {
            continue;
        };
        let body_close = bc as usize;

        let then_clean = &clean[body_open + 1..body_close];
        let then_raw = &source[body_open + 1..body_close];
        let Some((ret1_start, expr1, stmt1)) = trailing_return(then_clean, then_raw) else {
            continue;
        };
        let body_prefix_clean = &then_clean[..ret1_start];
        if body_prefix_clean.iter().all(|&c| py_isspace(c)) {
            continue;
        }
        // If `R1` references any identifier, do not move it out of a block that declares locals.
        if has_identifier(&expr1) && decl_re.search(body_prefix_clean, 0).is_some() {
            continue;
        }

        let owner = enclosing_block(clean, hs as isize, part.opening as isize).unwrap_or(-1);
        let owner_close = if owner >= 0 {
            close(clean, owner, &['{'], &['}']).unwrap_or(-1)
        } else {
            high as isize
        };
        if owner_close < 0 || (owner_close as usize) <= body_close {
            continue;
        }
        let oc = owner_close as usize;
        let after_clean = &clean[body_close + 1..oc];
        let after_raw = &source[body_close + 1..oc];

        // Match either:
        // Form A: `} return R2;`
        // Form B: `} else { return R2; }` (with only whitespace until owner_close)
        let (expr2, stmt2, replace_end) = if let Some(eb) = else_blk.match_at(after_clean, 0) {
            let else_open = body_close + 1 + eb[1].unwrap() - 1;
            let Some(ec) = close(clean, else_open as isize, &['{'], &['}']).filter(|&c| c >= 0) else {
                continue;
            };
            let else_close = ec as usize;
            if else_close >= oc || clean[else_close + 1..oc].iter().any(|&c| !py_isspace(c)) {
                continue;
            }
            let Some((e2, s2)) = only_return(
                &clean[else_open + 1..else_close],
                &source[else_open + 1..else_close],
            ) else {
                continue;
            };
            (e2, s2, else_close + 1)
        } else {
            let Some((e2, s2)) = only_return(after_clean, after_raw) else {
                continue;
            };
            // Replace up to the end of `return R2;` (preserving trailing whitespace/newline before `}`).
            let tail_trim = rstrip(after_raw).len();
            (e2, s2, body_close + 1 + tail_trim)
        };

        if expr1 == expr2 {
            continue;
        }

        let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let pre = &source[line..hs];
        let indent: Text = if pre.iter().all(|&c| py_isspace(c)) {
            pre.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
        } else {
            vec![]
        };

        let then_prefix_raw = rstrip(&source[body_open + 1..body_open + 1 + ret1_start]);
        let mut replacement: Text = source[hs..body_open + 1].to_vec();
        replacement.extend_from_slice(then_prefix_raw);
        replacement.push('\n');
        replacement.extend_from_slice(&indent);
        replacement.extend(cs("} else {\n"));
        replacement.extend_from_slice(&indent);
        replacement.extend(cs("    "));
        replacement.extend_from_slice(&stmt2);
        replacement.push('\n');
        replacement.extend_from_slice(&indent);
        replacement.extend(cs("}\n"));
        replacement.extend_from_slice(&indent);
        replacement.extend_from_slice(&stmt1);

        let child = edit(source, &[(hs, replace_end, replacement)]);
        if !out.iter().any(|(_, existing)| existing == &child) {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "if_tail_return_past_else.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str, func: &str) -> Vec<String> {
        variants(&cs(source), &cs(func))
            .into_iter()
            .map(|(fam, child)| {
                assert_eq!(fam, cs(FAMILY));
                child.into_iter().collect()
            })
            .collect()
    }

    #[test]
    fn sinks_if_tail_return_past_else_for_func_803030a8_shape() {
        let src = "\
s32 func_80303100(void *arg0);

s32 func_803030A8(void *arg0) {
    void *temp_v0;

    if (func_80303100(arg0) != 0) {
        temp_v0 = *(void **)arg0;
        if (*(f32 *)((s8 *)temp_v0 + 4) < *(f32 *)((s8 *)arg0 + 0x14)) {
            return 1;
        }
        return 0xFF;
    }
    return 0;
}
";
        let got = run(src, "func_803030A8");
        assert_eq!(got.len(), 1);
        let expected = "\
s32 func_80303100(void *arg0);

s32 func_803030A8(void *arg0) {
    void *temp_v0;

    if (func_80303100(arg0) != 0) {
        temp_v0 = *(void **)arg0;
        if (*(f32 *)((s8 *)temp_v0 + 4) < *(f32 *)((s8 *)arg0 + 0x14)) {
            return 1;
        }
    } else {
        return 0;
    }
    return 0xFF;
}
";
        assert_eq!(got[0], expected);
    }

    #[test]
    fn handles_explicit_else_return_form() {
        let src = "\
s32 f(s32 a, s32 b) {
    if (a != 0) {
        if (b < 0) {
            return 1;
        }
        return 0xFF;
    } else {
        return 0;
    }
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 1);
        assert!(got[0].contains("} else {\n        return 0;\n    }\n    return 0xFF;"));
    }

    #[test]
    fn skips_when_returns_are_equal() {
        let src = "\
s32 f(s32 a, s32 b) {
    if (a != 0) {
        if (b < 0) {
            return 1;
        }
        return 0;
    }
    return 0;
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn skips_when_return_uses_inner_local() {
        let src = "\
s32 f(s32 a) {
    if (a != 0) {
        s32 x = a + 1;
        return x;
    }
    return 0;
}
";
        assert!(run(src, "f").is_empty());
    }
}
