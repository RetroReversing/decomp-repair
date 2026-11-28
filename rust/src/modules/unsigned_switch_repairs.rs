//! unsigned_switch_repairs.py: a switch on a signed value compared as unsigned (`switch ((u32)x)`).
//! Domain: a case label such as `010` (a decimal with a leading zero), which Python's `int(..., 0)` rejects, makes `variants`
//! answer `None` (keep the Python, which raises).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, int0, join};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "unsigned_switch";

/// `_value(text)`: the label's number; `Ok(None)` when it is no plain number, `Ok(Some(None))`... see `variants` for the huge case.
fn value(t: &[char]) -> Result<Option<Option<u128>>, ()> {
    let t = strip(t);
    let Some(m) = fullmatch(&[&cs(r"(0[xX][0-9a-fA-F]+|\d+)[uUlL]*")], 0, t) else { return Ok(None) };
    let digits = grp(t, &m, 1).unwrap();
    match int0(digits) {
        Ok(v) => Ok(Some(v)),
        Err(()) => Err(()),
    }
}

/// `variants(source, name)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut result: Vec<(Text, Text)> = vec![];
    let cast = re(r"^\(\s*(?:u8|u16|u32|unsigned\b[^)]*)\s*\)");
    let case = re(r"\bcase\s+([^:]+?)\s*:");
    for sw in finditer(&re(r"\bswitch\s*\("), &clean, span.0, span.1) {
        let sw_end = sw[1].unwrap();
        let Some(paren_end) = close(&clean, sw_end - 1, '(', ')') else { continue };
        let operand = strip(slice(source, sw_end, paren_end - 1));
        if operand.is_empty() || cast.match_at(operand, 0).is_some() {
            continue;
        }
        let Some(opening) = (paren_end..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { continue };
        if !strip(&clean[paren_end..opening]).is_empty() {
            continue;
        }
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        let mut values: Vec<Option<u128>> = vec![];
        for m in finditer(&case, &clean, opening, end) {
            let label = grp(&clean, &m, 1).unwrap();
            // None: not a plain number; a number past 128 bits counts as huge (never below 2**31)
            match value(label) {
                Err(()) => return None,
                Ok(None) => values.push(None),
                Ok(Some(v)) => values.push(Some(v.unwrap_or(u128::MAX))),
            }
        }
        if values.is_empty() || values.iter().any(|v| v.map_or(true, |x| x >= 1u128 << 31)) {
            continue;
        }
        let plain = fullmatch(&[&cs(r"[A-Za-z_]\w*")], 0, operand).is_some();
        let inner = if plain { join(&[&cs("(u32)"), operand]) } else { join(&[&cs("(u32)("), operand, &cs(")")]) };
        result.push((cs(FAMILY), join(&[&source[..sw_end], &inner, &source[paren_end - 1..]])));
        if result.len() >= 4 {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_switch_repairs.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
