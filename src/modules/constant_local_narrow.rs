//! constant_local_narrow.py: a local that only ever holds small constants, declared as narrow as they are.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::cs;

const FAMILY: &str = "constant_local_narrow";
const IDENT: &str = r"[A-Za-z_]\w*";
const RANGES: [(&str, i128, i128); 4] = [("s16", -0x8000, 0x7FFF), ("u16", 0, 0xFFFF), ("s8", -0x80, 0x7F), ("u8", 0, 0xFF)];

/// `int(text.replace(' ', ''), 0)` for the text `LITERAL` captured. `None`: Python raises (`0777`, a tab inside the
/// number) or the text has a non-ASCII digit or does not fit an `i128`: all left to Python.
pub fn literal_value(t: &[char]) -> Option<i128> {
    let t: Vec<char> = t.iter().copied().filter(|&c| c != ' ').collect();
    if t.iter().any(|c| !c.is_ascii() || c.is_ascii_whitespace() || *c == '\x0b') {
        return None;
    }
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, &t[..]) };
    let (radix, digits) = if rest.len() >= 2 && rest[0] == '0' && (rest[1] == 'x' || rest[1] == 'X') { (16, &rest[2..]) } else { (10, rest) };
    if digits.is_empty() || !digits.iter().all(|c| c.is_digit(radix)) {
        return None;
    }
    if radix == 10 && digits.len() > 1 && digits[0] == '0' && digits.iter().any(|&c| c != '0') {
        return None;
    }
    let mut v: i128 = 0;
    for c in digits {
        v = v.checked_mul(radix as i128)?.checked_add(c.to_digit(radix).unwrap() as i128)?;
    }
    Some(if neg { -v } else { v })
}

/// `variants(source, name)`. `None`: a constant that Python's `int(text, 0)` rejects or that this twin does not read
/// (see `literal_value`): keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = slice(&part.clean, part.opening, part.end);
    let decl = re(&format!(r"(?<=[;{{}}])\s*(?P<type>s32|int|u32)\s+(?P<name>{IDENT})\s*(?P<init>=\s*[^;,]+)?;"));
    let (gt, gn) = (decl.names["type"], decl.names["name"]);
    let literal = re(r"^\s*(-?\s*(?:0[xX][0-9a-fA-F]+|\d+))\s*\Z");
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&decl, body, 0, body.len()) {
        let var: String = group(body, &hit, gn).iter().collect();
        if re(&format!(r"(?&)\s*{var}\b|(?:\+\+|--)\s*{var}\b|\b{var}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])=)")).search(body, 0).is_some() {
            continue;
        }
        let declared = format!(r"\b(?:s32|int|u32|s16|u16|s8|u8|short|char|f32|float)\b[\s*]+{var}\b");
        if finditer(&re(&declared), body, 0, body.len()).len() != 1 {
            continue;
        }
        let values: Vec<Vec<char>> = finditer(&re(&format!(r"(?<![.>\w]){var}\s*=(?!=)([^;]*);")), body, 0, body.len())
            .iter()
            .map(|m| group(body, m, 1).to_vec())
            .collect();
        let numbers: Vec<Option<Vec<Option<usize>>>> = values.iter().map(|v| literal.search(v, 0)).collect();
        if values.is_empty() || numbers.iter().any(|n| n.is_none()) {
            continue;
        }
        let mut parsed = vec![];
        for (v, n) in values.iter().zip(&numbers) {
            parsed.push(literal_value(group(v, n.as_ref().unwrap(), 1))?);
        }
        for (type_, low, high) in RANGES {
            if parsed.iter().all(|&v| low <= v && v <= high) {
                let (a, b) = span(&hit, gt);
                let text = edit(source, &[(part.opening + a, part.opening + b, cs(type_))]);
                let item = (cs(FAMILY), text);
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
        if out.len() >= 8 {
            break;
        }
    }
    out.truncate(8);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_local_narrow.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
