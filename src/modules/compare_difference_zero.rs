//! Rust-only repair: rewrite an integer equality/inequality guard between `if (a != b)` and
//! `if (a - b != 0)` (and `==` likewise).
//!
//! Under IDO 5.3 `-O2`, `if (len != (u32) a3)` and `if (len - a3 != 0)` both lower to the same
//! `beq` instruction, but the subtraction expression allocates an extra temporary register slot
//! during lowering, shifting subsequent temporaries (`$t3/$t4` -> `$t4/$t5`) by one without
//! changing the instruction stream. On `aero-fighters-assaul` `func_8022B460` (N64, IDO 5.3 `-O2`),
//! rewriting `if (len != (u32) a3)` to `if (len - a3 != 0)` drops all five trailing register diffs
//! (25 -> 0).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "compare_difference_zero";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compare_difference_zero",
    families: &["compare_difference_zero"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn is_zero_or_null(tok: &str) -> bool {
    matches!(tok, "0" | "0U" | "0u" | "0L" | "0l" | "0UL" | "0ul" | "NULL")
}

/// Identifiers declared as float/double or pointer inside the function signature or body.
/// Subtracting floats can differ on NaN/signed-zero, and subtracting pointers fails for `void *`
/// or mismatched types, so we skip those identifiers.
fn non_integer_idents(clean: &[char], fn_start: usize, fn_end: usize) -> HashSet<String> {
    let mut bad = HashSet::new();
    let ptr_re = re(&format!(r"\*\s*(?:const\s+|volatile\s+)*({IDENT})"));
    for m in finditer(&ptr_re, clean, fn_start, fn_end) {
        bad.insert(st(group(clean, &m, 1)));
    }
    let flt_re = re(&format!(r"\b(?:f32|f64|float|double)\s+(?:const\s+|volatile\s+)*({IDENT})"));
    for m in finditer(&flt_re, clean, fn_start, fn_end) {
        bad.insert(st(group(clean, &m, 1)));
    }
    bad
}

fn strip_leading_cast(expr: &str) -> Option<&str> {
    let trimmed = expr.trim();
    if !trimmed.starts_with('(') {
        return None;
    }
    let close = trimmed.find(')')?;
    let cast_inner = trimmed[1..close].trim();
    if cast_inner.is_empty() || cast_inner.contains('(') || cast_inner.contains('*') {
        return None;
    }
    let rest = trimmed[close + 1..].trim();
    if rest.is_empty() {
        return None;
    }
    Some(rest)
}

/// `variants(source, name)`: rewrite simple integer `if (a != b)` <-> `if (a - b != 0)` (and `==`).
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sig_start = clean[..part.opening]
        .iter()
        .rposition(|&c| c == '\n' && clean[..part.opening].len() > 0)
        .map_or(0, |p| {
            // Walk back up to 400 chars to cover the function signature line.
            part.opening.saturating_sub(400).min(p)
        });
    let bad = non_integer_idents(clean, sig_start, part.end);

    let operand = format!(r"(?:\(\s*[A-Za-z_]\w*\s*\)\s*)?{IDENT}");
    let eq_pat = re_m(&format!(
        r"\bif\s*\(\s*({operand})\s*([!=]=)\s*({operand})\s*\)"
    ));
    let sub_pat = re_m(&format!(
        r"\bif\s*\(\s*({operand})\s*-\s*({operand})\s*([!=]=)\s*0[UuLl]*\s*\)"
    ));

    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&eq_pat, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let lhs_raw = st(group(clean, &m, 1));
        let op = st(group(clean, &m, 2));
        let rhs_raw = st(group(clean, &m, 3));
        let lhs_id = strip_leading_cast(&lhs_raw).unwrap_or(lhs_raw.trim());
        let rhs_id = strip_leading_cast(&rhs_raw).unwrap_or(rhs_raw.trim());
        if is_zero_or_null(lhs_id) || is_zero_or_null(rhs_id) {
            continue;
        }
        if bad.contains(lhs_id) || bad.contains(rhs_id) {
            continue;
        }
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let plain = format!("if ({lhs_id} - {rhs_id} {op} 0)");
        let cand = edit(source, &[(a, b, cs(&plain))]);
        if cand != source && !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
        if lhs_raw.trim() != lhs_id || rhs_raw.trim() != rhs_id {
            let casted = format!("if ({} - {} {op} 0)", lhs_raw.trim(), rhs_raw.trim());
            let cand2 = edit(source, &[(a, b, cs(&casted))]);
            if cand2 != source && !out.iter().any(|(_, t)| *t == cand2) {
                out.push((cs(FAMILY), cand2));
            }
        }
    }

    for m in finditer(&sub_pat, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let lhs_raw = st(group(clean, &m, 1));
        let rhs_raw = st(group(clean, &m, 2));
        let op = st(group(clean, &m, 3));
        let lhs_id = strip_leading_cast(&lhs_raw).unwrap_or(lhs_raw.trim());
        let rhs_id = strip_leading_cast(&rhs_raw).unwrap_or(rhs_raw.trim());
        if is_zero_or_null(lhs_id) || is_zero_or_null(rhs_id) {
            continue;
        }
        if bad.contains(lhs_id) || bad.contains(rhs_id) {
            continue;
        }
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let collapsed = format!("if ({} {op} {})", lhs_raw.trim(), rhs_raw.trim());
        let cand = edit(source, &[(a, b, cs(&collapsed))]);
        if cand != source && !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_difference_zero.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DRAFT: &str = "void f(u8 *dst, s32 src, u32 len) {
    s32 aligned = ((s32) dst + 7) & ~7;
    s32 a3 = aligned - (s32) dst;
    if (len != (u32) a3) {
        callee(aligned, src + a3, len - a3);
    }
}
";

    fn texts(src: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs("f")).into_iter().map(|(f, t)| (st(&f), st(&t))).collect()
    }

    #[test]
    fn rewrites_inequality_to_difference_zero() {
        let out = texts(DRAFT);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].0, FAMILY);
        assert!(out[0].1.contains("if (len - a3 != 0) {"));
        assert!(out[1].1.contains("if (len - (u32) a3 != 0) {"));
    }

    #[test]
    fn rewrites_difference_zero_back_to_equality() {
        let src = DRAFT.replace("if (len != (u32) a3)", "if (len - a3 != 0)");
        let out = texts(&src);
        assert_eq!(out.len(), 1);
        assert!(out[0].1.contains("if (len != a3) {"));
    }

    #[test]
    fn skips_zero_floats_and_pointers() {
        let zero = "void f(u32 len) { if (len != 0) { callee(); } }\n";
        assert!(texts(zero).is_empty());

        let flt = "void f(f32 a, f32 b) { if (a != b) { callee(); } }\n";
        assert!(texts(flt).is_empty());

        let ptr = "void f(u8 *a, u8 *b) { if (a != b) { callee(); } }\n";
        assert!(texts(ptr).is_empty());
    }
}
