//! symbol_low_half_offset.py: an offset that is the low half of the symbol's own address, written as 0.
//! Returns `None` (`"ni"`) when `int(..., 0)` in Python raises `ValueError` on a leading-zero decimal literal (e.g. `010`,
//! `-010`, `08`) or overflows `i128`, preserving Python's short-circuit order (`_is_low_half` before `_seen_raw`, and early
//! exit on `%hi(symbol)` absence or the first matching `_RAW` access).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{contains, digit_value, finditer, group, py_int, re, Edit};
use super::wave10_p_util::{gn, gspan};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "symbol_low_half_offset";
const LIMIT: usize = 6;
const NUMBER: &str = r"(?P<k>-?\s*(?:0[xX][0-9A-Fa-f]+|\d+))";
const SYMBOL: &str = r"(?P<symbol>D_(?P<address>[0-9A-Fa-f]{8}))";

fn int0_chars(t: &[char]) -> Option<i128> {
    let clean: Vec<char> = t.iter().copied().filter(|&c| !py_isspace(c)).collect();
    if clean.is_empty() {
        return None;
    }
    let body = if clean[0] == '-' { &clean[1..] } else { &clean[..] };
    if body.len() > 1 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') {
        return py_int(&clean, 16);
    }
    if body.len() > 1 && digit_value(body[0]) == Some(0) && body.iter().any(|&c| digit_value(c) != Some(0)) {
        return None;
    }
    py_int(&clean, 10)
}

fn is_low_half(offset: i128, address: u32) -> bool {
    let low = (address & 0xFFFF) as i128;
    let signed_low = if (low & 0x8000) != 0 { low - 0x10000 } else { low };
    offset != 0 && (offset == low || offset == signed_low)
}

fn seen_raw(asm: &[char], symbol: &[char], offset: i128) -> Option<bool> {
    let sym_str: String = symbol.iter().collect();
    if !contains(asm, &format!("%hi({sym_str})")) {
        return Some(false);
    }
    let raw_re = re(r"\b(?:l[bhw]u?|s[bhw]|[ls][wd]c1)\s+\$\w+\s*,\s*(-?(?:0[xX][0-9A-Fa-f]+|\d+))\(\$\w+\)");
    for hit in raw_re.find_all(asm) {
        let val = int0_chars(group(asm, &hit, 1))?;
        if (val & 0xFFFF) == (offset & 0xFFFF) {
            return Some(true);
        }
    }
    Some(false)
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let field_re = re(&format!(r"(?<!\w)M2C_FIELD\(\s*&\s*{SYMBOL}\s*,[^,;()]*\*\s*,\s*{NUMBER}\s*\)"));
    let cast_re = re(&format!(r"\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&\s*{SYMBOL}\s*\+\s*{NUMBER}(?=\s*\))"));
    let mut uses: Vec<Edit> = Vec::new();
    for pattern in [&field_re, &cast_re] {
        for hit in finditer(pattern, &part.clean, part.opening, part.end) {
            let k_text = gn(&part.clean, &hit, pattern, "k");
            let offset = int0_chars(&k_text)?;
            let addr_str: String = gn(&part.clean, &hit, pattern, "address").into_iter().collect();
            let address = u32::from_str_radix(&addr_str, 16).ok()?;
            if !is_low_half(offset, address) {
                continue;
            }
            let symbol = gn(&part.clean, &hit, pattern, "symbol");
            if !asm.is_empty() && !seen_raw(asm, &symbol, offset)? {
                continue;
            }
            let (ks, ke) = gspan(&hit, pattern, "k").unwrap();
            uses.push((ks, ke, cs("0")));
        }
    }
    if uses.is_empty() {
        return Some(vec![]);
    }
    uses.sort();
    let mut choices: Vec<Vec<Edit>> = Vec::new();
    choices.push(uses.clone());
    if uses.len() > 1 {
        for u in uses {
            choices.push(vec![u]);
        }
    }
    choices.truncate(LIMIT);
    Some(choices.into_iter().map(|c| (FAMILY.to_string(), edit(source, &c))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_low_half_offset.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
