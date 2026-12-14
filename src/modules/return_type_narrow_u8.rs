//! Rust-only repair: narrow a function's `s32`/`u32`/`int` return type to `u8`
//! when every `return` expression is a byte-range value (`0..=255`, a `u8`
//! local/parameter, a `(u8)` cast, or an `& 0xFF` mask) and at least one return
//! carries non-boolean byte evidence (`u8` var/cast/mask or literal `2..=255`).
//!
//! Under IDO (5.3 and 7.1), declaring a byte-returning function as `s32` instead
//! of `u8` changes register allocation and loop-exit narrowing (`675 -> 15`
//! under `ido-7.1` and `675 -> 0` under `ido-5.3` on `func_8021C52C`).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_type_narrow_u8",
    families: &["return_type_narrow_u8"],
    needs: &["source", "name"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "return_type_narrow_u8";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_byte_literal(expr: &str) -> Option<u32> {
    let s = expr.trim().trim_end_matches(|c| c == 'u' || c == 'U');
    if s.is_empty() || s.starts_with('-') || s.starts_with('+') {
        return None;
    }
    let val = if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        s.parse::<u32>().ok()?
    };
    (val <= 0xFF).then_some(val)
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let trimmed = s.trim();
        if !(trimmed.starts_with('(') && trimmed.ends_with(')')) {
            return trimmed;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, ch) in trimmed.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < trimmed.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &trimmed[1..trimmed.len() - 1];
        } else {
            return trimmed;
        }
    }
}

fn collect_u8_vars(clean: &[char], start: usize, end: usize) -> HashSet<String> {
    let mut vars = HashSet::new();
    let decl_re = re(&format!(r"\b(?:u8|unsigned\s+char)\s+({IDENT})\b"));
    for m in finditer(&decl_re, clean, start, end) {
        let var = to_string(group(clean, &m, 1));
        vars.insert(var);
    }
    vars
}

fn is_masked_u8(expr: &str) -> bool {
    let Some((lhs, rhs)) = expr.rsplit_once('&') else {
        return false;
    };
    if lhs.trim_end().ends_with('&') {
        return false;
    }
    matches!(parse_byte_literal(rhs), Some(0xFF))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fn_name = to_string(name);

    let sig_re = re(&format!(r"\b(s32|u32|int)\s+{fn_name}\s*\("));
    let Some(sig_m) = finditer(&sig_re, clean, 0, part.opening).into_iter().next() else {
        return vec![];
    };
    let (Some(type_start), Some(type_end)) = (sig_m[2], sig_m[3]) else {
        return vec![];
    };

    // Collect u8 parameters and locals (skipping any pointer declarations like `u8 *p`
    // because the regex requires whitespace directly followed by IDENT).
    let mut u8_vars = collect_u8_vars(clean, sig_m[1].unwrap_or(0), part.opening);
    u8_vars.extend(collect_u8_vars(clean, part.opening, part.end));

    // Reject bare `return;` statements.
    let bare_ret_re = re(r"\breturn\s*;");
    if !finditer(&bare_ret_re, clean, part.opening, part.end).is_empty() {
        return vec![];
    }

    let ret_re = re(r"\breturn\s+([^;]+);");
    let returns = finditer(&ret_re, clean, part.opening, part.end);
    if returns.is_empty() {
        return vec![];
    }

    let u8_cast_re = re(r"^\(\s*(?:u8|unsigned\s+char)\s*\)");

    let mut has_strong_byte_evidence = false;
    for rm in returns {
        let raw_expr = to_string(group(clean, &rm, 1));
        let expr = strip_outer_parens(&raw_expr);
        if let Some(val) = parse_byte_literal(expr) {
            if val >= 2 {
                has_strong_byte_evidence = true;
            }
            continue;
        }
        if u8_vars.contains(expr) {
            has_strong_byte_evidence = true;
            continue;
        }
        let expr_chars: Vec<char> = expr.chars().collect();
        if !finditer(&u8_cast_re, &expr_chars, 0, expr_chars.len()).is_empty()
            || is_masked_u8(expr)
        {
            has_strong_byte_evidence = true;
            continue;
        }
        // Found a return expression that is not provably byte-ranged.
        return vec![];
    }

    if !has_strong_byte_evidence {
        return vec![];
    }

    let cand = edit(source, &[(type_start, type_end, cs("u8"))]);
    if cand == source {
        return vec![];
    }
    vec![(cs(FAMILY), cand)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_type_narrow_u8.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrows_s32_return_to_u8_for_byte_countdown_search() {
        let src = cs(
            "typedef struct { u8 pad[0xC]; f32 *arr; u8 count; } S;\n\
             s32 func_8021C52C(S *arg0, f32 arg1) {\n\
                 f32 *arr = arg0->arr;\n\
                 u8 n = arg0->count;\n\
                 u8 i;\n\
                 if (arr[n - 1] <= arg1) return 0xFF;\n\
                 for (i = n; i > 0; i--) {\n\
                     if (arr[i - 1] < arg1) return i;\n\
                 }\n\
                 return 0;\n\
             }\n",
        );
        let res = variants(&src, &cs("func_8021C52C"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(out.contains("u8 func_8021C52C(S *arg0, f32 arg1)"));
        assert!(!out.contains("s32 func_8021C52C("));
    }

    #[test]
    fn narrows_int_return_with_cast_and_mask() {
        let src = cs(
            "int helper(s32 x) {\n\
                 if (x < 0) return 0;\n\
                 return (x & 0xFF);\n\
             }\n",
        );
        let res = variants(&src, &cs("helper"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).starts_with("u8 helper(s32 x)"));
    }

    #[test]
    fn skips_out_of_range_or_plain_bool_or_wide_local_returns() {
        let neg = cs("s32 f(s32 x) {\n    if (x) return -1;\n    return 0xFF;\n}\n");
        assert!(variants(&neg, &cs("f")).is_empty());

        let too_big = cs("s32 f(s32 x) {\n    if (x) return 0x100;\n    return 0;\n}\n");
        assert!(variants(&too_big, &cs("f")).is_empty());

        let bool_only = cs("s32 f(s32 x) {\n    if (x) return 1;\n    return 0;\n}\n");
        assert!(variants(&bool_only, &cs("f")).is_empty());

        let wide_var = cs("s32 f(s32 x) {\n    s32 y = x;\n    if (x) return y;\n    return 0xFF;\n}\n");
        assert!(variants(&wide_var, &cs("f")).is_empty());
    }
}
