//! unknown32_float_repairs.py: m2c's `M2C_UNK32` fields as the `f32` the target moves them as, when the target has a
//! float load or store at one of the offsets the accesses use.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `int(text, 0)`: a sign, then a `0x` hexadecimal or a decimal without leading zeros (`00` is fine). `None`: Python
/// raises `ValueError` (a decimal such as `010`) or the value does not fit.
fn int0(text: &[char]) -> Option<i128> {
    let digits = text.strip_prefix(&['-']).unwrap_or(text);
    if digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X') {
        return super::pattern_repairs::py_int(text, 16);
    }
    if digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') {
        return None;
    }
    super::pattern_repairs::py_int(text, 10)
}

/// `variants(source, name, asm)`: `[(family, new_source)]`. `None`: an offset such as `010` that `int(x, 0)` rejects
/// (Python raises): keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() || !slice(source, span.0, span.1).windows(9).any(|w| w == cs("M2C_UNK32").as_slice()) {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else {
        return Some(vec![]);
    };
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    let mut floats: BTreeSet<i128> = BTreeSet::new();
    let load = re(r"\b(?:lwc1|swc1)\s+\$\w+\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*\(");
    for m in finditer(&load, asm, 0, asm.len()) {
        floats.insert(int0(group(asm, &m, 1))?);
    }
    let mut offsets: BTreeSet<i128> = BTreeSet::new();
    let region = slice(&clean, opening, end);
    let field = re(r"M2C_UNK32\s*\*\s*,\s*(0x[0-9a-fA-F]+|\d+)\s*\)");
    for m in finditer(&field, region, 0, region.len()) {
        offsets.insert(int0(group(region, &m, 1))?);
    }
    if floats.intersection(&offsets).next().is_none() {
        return Some(vec![]);
    }
    let mut text = slice(source, 0, opening).to_vec();
    text.extend(sub(&re(r"\bM2C_UNK32\b"), slice(source, opening, end), &cs("f32")));
    text.extend_from_slice(slice_from(source, end));
    Some(if text != source { vec![(cs("unknown32_float"), text)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unknown32_float_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
