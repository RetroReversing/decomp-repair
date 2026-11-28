//! narrow_copy_source_swap.py: `N = E; W = N;` (narrow local, wide copy) rewritten so the wide local takes the expression.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, rstrip, lstrip, slice, span};
use super::wave5_l_util::*;

const FAMILY: &str = "narrow_copy_source_swap";
const LIMIT: usize = 6;
const NARROW: &str = r"(?:u8|s8|u16|s16|unsigned char|signed char|unsigned short|short|char)";
const WIDE: &str = r"(?:u32|s32|int|long|unsigned int|unsigned long|unsigned)";

fn declared(body: &[char], kind: &str, name: &[char]) -> bool {
    re_m(&format!(r"^[ \t]*(?:register\s+)?{kind}[ \t]+{}[ \t]*;", esc(name))).search(body, 0).is_some()
}

/// `int(text, 0)` for a hex or decimal literal the pattern matched; `None` where Python raises (leading zeros) or it overflows.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    let v = py_int(t, 10)?;
    if t.len() > 1 && t[0] == '0' && v != 0 {
        return None;
    }
    Some(v)
}

/// `_narrow_read`; `None` when Python's `int(..., 0)` raises.
fn narrow_read(rest: &[char], rs: usize, re_: usize, bits: u32) -> Option<bool> {
    let tail = &rest[re_..];
    let after = re(r"\s*&\s*(0[xX][0-9a-fA-F]+|\d+)").match_at(tail, 0);
    let before = re(r"\(\s*(?:u8|s8|u16|s16)\s*\)\s*$").search(&rest[..rs], 0);
    if let Some(a) = after {
        let n = int0(group(tail, &a, 1))?;
        if n < (1i128 << bits) {
            return Some(true);
        }
    }
    Some(before.is_some())
}

/// `variants(source, name, header='')`; `None` where Python raises `ValueError` (an octal-looking mask such as `&017`).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end - 1);
    let body = slice(clean, lo, hi);
    let mut out = vec![];
    let pair = re_m(&format!(
        r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+);[ \t]*\n([ \t]*)({IDENT})\s*=\s*\2\s*;[ \t]*\n"
    ));
    for found in finditer(&pair, clean, lo, hi) {
        let (narrow, wide) = (group(clean, &found, 2), group(clean, &found, 5));
        let (es, ee) = span(&found, 3);
        let expr = &source[es..ee];
        if narrow == wide || re(&format!(r"\b(?:{}|{})\b", esc(narrow), esc(wide))).search(expr, 0).is_some() {
            continue;
        }
        if !(declared(body, NARROW, narrow) && declared(body, WIDE, wide)) {
            continue;
        }
        let bits = if re_m(&format!(
            r"^[ \t]*(?:register\s+)?(?:u8|s8|unsigned char|signed char|char)[ \t]+{}[ \t]*;", esc(narrow))).search(body, 0).is_some() { 8 } else { 16 };
        let rest = slice(clean, found[1].unwrap(), hi);
        let reads = re(&format!(r"(?<![\w.>]){}\b(?!\s*=(?!=))", esc(wide))).find_all(rest);
        let mut all = true;
        for m in &reads {
            if !narrow_read(rest, m[0].unwrap(), m[1].unwrap(), bits)? {
                all = false;
                break;
            }
        }
        if !all {
            continue;
        }
        let mut text: Text = source[..found[0].unwrap()].to_vec();
        let (i1, i2) = (group(source, &found, 1), group(source, &found, 4));
        text.extend_from_slice(i1);
        text.extend_from_slice(wide);
        text.extend(" = ".chars());
        text.extend_from_slice(rstrip(lstrip(expr)));
        text.extend(";\n".chars());
        text.extend_from_slice(i2);
        text.extend_from_slice(narrow);
        text.extend(" = ".chars());
        text.extend_from_slice(wide);
        text.extend(";\n".chars());
        text.extend_from_slice(&source[found[1].unwrap()..]);
        out.push((FAMILY.to_string(), text));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_copy_source_swap.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
