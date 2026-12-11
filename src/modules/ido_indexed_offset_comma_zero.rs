//! Rust-only repair: wrap the trailing byte offset in an indexed byte-pointer address as `((0, CONST))`
//! so IDO 7.1 keeps the base register first in `addu`.
//!
//! Under IDO 7.1 (`-O2 -mips2`), an indexed byte-pointer address written as
//! `((((s8 *) base) + (idx << 5)) + 0x14)` lets the compiler fold/reassociate the constant offset and emit
//! `addu $t9, $t8, $s2` (scaled index first, base second), whereas wrapping the trailing constant as
//! `+ ((0, 0x14))` inhibits that reassociation and emits `addu $t9, $s2, $t8` (base first, scaled index
//! second). In an N64 flight-action game function (119 instructions, IDO 7.1), five indexed accesses already
//! carried `((0, offset))` and the single remaining unwrapped `+ 0x14` inside a multi-argument call scored 5
//! (one swapped `addu`); wrapping that offset closed it to score 0.
//!
//! Emits one child per unwrapped indexed byte-pointer offset (capped at 8) and, when at least two sites exist,
//! one combined child wrapping all of them (`ido_indexed_offset_comma_zero_all`).

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_indexed_offset_comma_zero",
    families: &[
        "ido_indexed_offset_comma_zero",
        "ido_indexed_offset_comma_zero_all",
    ],
    needs: &["source", "name"],
    order: 164,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_indexed_offset_comma_zero";
const FAMILY_ALL: &str = "ido_indexed_offset_comma_zero_all";
const MAX_SITES: usize = 8;

fn skip_ws(t: &[char], mut i: usize, end: usize) -> usize {
    while i < end && t[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn rskip_ws(t: &[char], start: usize, mut i: usize) -> usize {
    while i > start && t[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    i
}

/// Find the matching `(` for the `)` at `close`, searching backward down to `limit`.
fn matching_open_paren(t: &[char], limit: usize, close: usize) -> Option<usize> {
    if close <= limit || t[close] != ')' {
        return None;
    }
    let mut depth = 0i32;
    let mut i = close + 1;
    while i > limit {
        i -= 1;
        match t[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// Strip matching outer parentheses around `t[lo..hi]`.
fn strip_parens(t: &[char], mut lo: usize, mut hi: usize) -> (usize, usize) {
    loop {
        lo = skip_ws(t, lo, hi);
        hi = rskip_ws(t, lo, hi);
        if hi >= lo + 2 && t[lo] == '(' && t[hi - 1] == ')' {
            if matching_open_paren(t, lo, hi - 1) == Some(lo) {
                lo += 1;
                hi -= 1;
                continue;
            }
        }
        return (lo, hi);
    }
}

/// Split `t[lo..hi]` at a top-level `+` operator (outside parens/brackets).
fn split_top_add(t: &[char], lo: usize, hi: usize) -> Option<(usize, usize, usize, usize)> {
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut i = lo;
    while i < hi {
        match t[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '+' if paren == 0 && bracket == 0 => {
                let prev_plus = i > lo && t[i - 1] == '+';
                let next_plus = i + 1 < hi && (t[i + 1] == '+' || t[i + 1] == '=');
                if !prev_plus && !next_plus {
                    return Some((lo, i, i + 1, hi));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn is_byte_ptr_cast_expr(t: &[char], lo: usize, hi: usize) -> bool {
    let (lo, hi) = strip_parens(t, lo, hi);
    if lo >= hi || t[lo] != '(' {
        return false;
    }
    // Find the closing `)` of the cast.
    let mut depth = 0i32;
    let mut close = None;
    for (idx, &ch) in t[lo..hi].iter().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(lo + idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return false;
    };
    let cast: String = t[lo + 1..close]
        .iter()
        .filter(|c| !c.is_ascii_whitespace())
        .collect();
    matches!(
        cast.as_str(),
        "s8*" | "u8*" | "char*" | "signedchar*" | "unsignedchar*"
    )
}

fn is_scaled_index_expr(t: &[char], lo: usize, hi: usize) -> bool {
    let (lo, hi) = strip_parens(t, lo, hi);
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut i = lo;
    while i < hi {
        match t[i] {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '*' if paren == 0 && bracket == 0 => return true,
            '<' if paren == 0 && bracket == 0 && i + 1 < hi && t[i + 1] == '<' => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// Parse a positive integer literal (`0x...` or decimal) starting at `start`.
fn parse_nonzero_int(t: &[char], start: usize, end: usize) -> Option<usize> {
    if start >= end || !t[start].is_ascii_digit() {
        return None;
    }
    if t[start] == '0' && start + 1 < end && matches!(t[start + 1], 'x' | 'X') {
        let mut i = start + 2;
        let mut any_nonzero = false;
        while i < end && t[i].is_ascii_hexdigit() {
            if t[i] != '0' {
                any_nonzero = true;
            }
            i += 1;
        }
        if i == start + 2 || !any_nonzero {
            return None;
        }
        // Reject float or identifier suffix (allow u/U/l/L).
        while i < end && matches!(t[i], 'u' | 'U' | 'l' | 'L') {
            i += 1;
        }
        if i < end && (t[i].is_ascii_alphanumeric() || t[i] == '_' || t[i] == '.') {
            return None;
        }
        Some(i)
    } else if t[start] != '0' {
        let mut i = start;
        while i < end && t[i].is_ascii_digit() {
            i += 1;
        }
        while i < end && matches!(t[i], 'u' | 'U' | 'l' | 'L') {
            i += 1;
        }
        if i < end && (t[i].is_ascii_alphanumeric() || t[i] == '_' || t[i] == '.') {
            return None;
        }
        Some(i)
    } else {
        None
    }
}

/// Find `(const_start, const_end)` spans for unwrapped trailing byte offsets in
/// `((((s8 *) base) + (idx << k)) + CONST)` inside `clean[body_start..body_end]`.
fn find_sites(clean: &[char], body_start: usize, body_end: usize) -> Vec<(usize, usize)> {
    let mut sites = Vec::new();
    let mut i = body_start;
    while i < body_end {
        if clean[i] != '+' {
            i += 1;
            continue;
        }
        if (i > body_start && clean[i - 1] == '+')
            || (i + 1 < body_end && matches!(clean[i + 1], '+' | '='))
        {
            i += 1;
            continue;
        }

        let const_start = skip_ws(clean, i + 1, body_end);
        let Some(const_end) = parse_nonzero_int(clean, const_start, body_end) else {
            i += 1;
            continue;
        };
        let after = skip_ws(clean, const_end, body_end);
        if after >= body_end || clean[after] != ')' {
            i += 1;
            continue;
        }

        let before = rskip_ws(clean, body_start, i);
        if before <= body_start || clean[before - 1] != ')' {
            i += 1;
            continue;
        }
        let Some(lhs_open) = matching_open_paren(clean, body_start, before - 1) else {
            i += 1;
            continue;
        };
        let (inner_lo, inner_hi) = strip_parens(clean, lhs_open, before);
        let Some((l_lo, l_hi, r_lo, r_hi)) = split_top_add(clean, inner_lo, inner_hi) else {
            i += 1;
            continue;
        };
        let matches_order = (is_byte_ptr_cast_expr(clean, l_lo, l_hi)
            && is_scaled_index_expr(clean, r_lo, r_hi))
            || (is_scaled_index_expr(clean, l_lo, l_hi)
                && is_byte_ptr_cast_expr(clean, r_lo, r_hi));
        if matches_order {
            sites.push((const_start, const_end));
        }
        i = const_end;
    }
    sites
}

fn apply_sites(source: &[char], sites: &[(usize, usize)]) -> Vec<char> {
    let mut out = Vec::with_capacity(source.len() + sites.len() * 8);
    let mut pos = 0;
    for &(start, end) in sites {
        out.extend_from_slice(&source[pos..start]);
        out.extend_from_slice(&cs("((0, "));
        out.extend_from_slice(&source[start..end]);
        out.extend_from_slice(&cs("))"));
        pos = end;
    }
    out.extend_from_slice(&source[pos..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let sites = find_sites(&v.clean, v.opening, v.end);
    if sites.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for &site in sites.iter().take(MAX_SITES) {
        out.push((cs(FAMILY), apply_sites(source, &[site])));
    }
    if sites.len() >= 2 {
        out.push((cs(FAMILY_ALL), apply_sites(source, &sites)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_indexed_offset_comma_zero.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn wraps_single_unwrapped_offset_in_call_argument() {
        let src = cs(
            "void g(s32, s32, s32);\n\
             void f(s32 arg0, u8 *arg1) {\n\
               g(arg1[4], 5, *((s32 *) ((((s8 *) arg0) + (arg1[4] << 5)) + 0x14)));\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        assert_eq!(s(&res[0].0), FAMILY);
        assert!(s(&res[0].1).contains("((((s8 *) arg0) + (arg1[4] << 5)) + ((0, 0x14)))"));
    }

    #[test]
    fn skips_already_wrapped_offsets_and_emits_all_variant() {
        let src = cs(
            "void g(s32, s32);\n\
             void f(s32 arg0, u8 *arg1) {\n\
               g(*((u8 *) ((((s8 *) arg0) + (arg1[4] << 5)) + ((0, 0x1D)))),\n\
                 *((s32 *) ((((s8 *) arg0) + (arg1[4] << 5)) + 0x14)));\n\
               g(*((s32 *) ((((char *) arg0) + (arg1[4] * 0x20)) + 0x10)), 0);\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 3);
        assert_eq!(s(&res[0].0), FAMILY);
        assert_eq!(s(&res[1].0), FAMILY);
        assert_eq!(s(&res[2].0), FAMILY_ALL);
        let all = s(&res[2].1);
        assert!(all.contains("+ ((0, 0x1D))"));
        assert!(all.contains("+ ((0, 0x14))"));
        assert!(all.contains("+ ((0, 0x10))"));
        assert!(!all.contains("(0, (0,"));
    }

    #[test]
    fn ignores_non_indexed_or_zero_offset() {
        let src = cs(
            "void f(s32 arg0, s32 arg1) {\n\
               s32 a = *((s32 *) (((s8 *) arg0) + 0x14));\n\
               s32 b = *((s32 *) ((((s8 *) arg0) + (arg1 << 5)) + 0));\n\
             }\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
