//! masked_compare_unsigned.py: a comparison of a masked narrow value, cast to unsigned the way the target compares it.
//! Texts are `&[char]`, every index a code-point offset. Outer `None` of `variants`: a decimal mask with leading zeros
//! (`010`), where Python's `int(text, 0)` raises (keep the Python).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "masked_compare_unsigned";
const LIMIT: usize = 8;
const MASKED: &str = r"\(\s*[\w.\[\]]+(?:\s*->\s*\w+)?\s*&\s*(?:0[xX][0-9A-Fa-f]{1,4}|[0-9]{1,5})\s*\)";
const NARROW_READ: &str = r"\*\s*\(\s*\(\s*(?:u8|u16|unsigned\s+(?:char|short))\s*\*\s*\)";
const OPERATOR: &str = r"(?<![<>-])(?:<=|>=|<|>)(?![<>=])";

type Text = Vec<char>;

/// `_mask_ok(text)`; `None`: Python raises.
fn mask_ok(text: &[char]) -> Option<bool> {
    let Some(m) = re(r"&\s*(0[xX][0-9A-Fa-f]+|\d+)").search(text, 0) else { return Some(false) };
    let v: String = group(text, &m, 1).iter().collect();
    let value = if v.len() > 1 && (v.starts_with("0x") || v.starts_with("0X")) {
        u128::from_str_radix(&v[2..], 16).ok()?
    } else if v.len() > 1 && v.starts_with('0') && v.chars().any(|c| c != '0') {
        return None;
    } else {
        v.parse::<u128>().ok()?
    };
    Some(0 < value && value <= 0xFFFF)
}

fn children(source: &[char], clean: &[char], low: usize, high: usize, compare: &Regex, mirror: &Regex, cast: &Regex) -> Option<Vec<Edit>> {
    let mut out: Vec<Edit> = vec![];
    let masked_start = re(r"\(\s*[\w.\[\]]+\s*&");
    let wrap = |a: usize, b: usize| -> Edit {
        let mut t = cs("((u32) ");
        t.extend_from_slice(slice(source, a, b));
        t.push(')');
        (a, b, t)
    };
    for hit in finditer(compare, clean, low, high) {
        let (left, left_end) = span(&hit, 1);
        if cast.search(slice(clean, 0, left), 0).is_some() || !mask_ok(group(clean, &hit, 1))? { continue; }
        let right = group(clean, &hit, 3);
        if masked_start.match_at(right, 0).is_some() && !mask_ok(right)? { continue; }
        out.push(wrap(left, left_end));
    }
    for hit in finditer(mirror, clean, low, high) {
        let (right, right_end) = span(&hit, 4);
        if cast.search(slice(clean, 0, right), 0).is_some() || !mask_ok(group(clean, &hit, 4))? { continue; }
        out.push(wrap(right, right_end));
    }
    out.sort();
    out.dedup();
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let compare = re(&format!(r"({MASKED})\s*({OPERATOR})\s*({MASKED}|{NARROW_READ}|\(\s*(?:u8|u16)\s*\))"));
    let mirror = re(&format!(r"({NARROW_READ})([^;{{}}]*?)\)\s*({OPERATOR})\s*({MASKED})"));
    let cast = re(r"\(\s*(?:u32|unsigned(?:\s+int)?|unsigned\s+long)\s*\)\s*$");
    let mut items = children(source, &part.clean, part.opening + 1, part.end, &compare, &mirror, &cast)?;
    items.truncate(LIMIT);
    let mut out: Vec<(String, Text)> = items.iter().map(|i| (FAMILY.to_string(), edit(source, std::slice::from_ref(i)))).collect();
    if items.len() > 1 { out.push((FAMILY.to_string(), edit(source, &items))); }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_compare_unsigned.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
