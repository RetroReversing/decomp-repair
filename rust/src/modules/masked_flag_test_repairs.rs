//! masked_flag_test_repairs.py: m2c's `E & K & (comparison)` with the `!= 0` it dropped put back.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, slice_from};

type Text = Vec<char>;

const FAMILY: &str = "masked_flag_test";

/// `int(mask, 0) % 2` for the mask the pattern admits (`0x...` or decimal digits). `None`: Python's `int` raises
/// (a decimal with a leading zero and a nonzero digit) or the digits are not ASCII, so the Python answers.
fn mask_odd(mask: &[char]) -> Option<bool> {
    if mask.len() > 2 && mask[0] == '0' && (mask[1] == 'x' || mask[1] == 'X') {
        return mask.last()?.to_digit(16).map(|d| d % 2 == 1);
    }
    if !mask.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if mask.len() > 1 && mask[0] == '0' && mask.iter().any(|&c| c != '0') {
        return None;
    }
    Some(mask.last()?.to_digit(10)? % 2 == 1)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = match opening {
        Some(o) => close(&clean, o, '{', '}'),
        None => None,
    };
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if end == 0 {
        return Some(vec![]);
    }
    let mut text = source.to_vec();
    let if_re = re(r"\bif\s*\(");
    let region = slice(&clean, opening, end);
    let hits = finditer(&if_re, region, 0, region.len());
    let cond_re = re(r"(?:\s*(.+?)\s*&\s*((?:0[xX][0-9a-fA-F]+|\d+))\s*&\s*(\([^()]*(?:!=|==|<=|>=|<|>)[^()]*\))\s*)\Z");
    for hit in hits.iter().rev() {
        let cond_open = opening + hit[1].unwrap() - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        let cond = slice(source, cond_open + 1, cond_close - 1);
        let Some(m) = cond_re.match_at(cond, 0) else { continue };
        if mask_odd(group(cond, &m, 2))? {
            continue;
        }
        let (value, mask, test) = (group(cond, &m, 1), group(cond, &m, 2), group(cond, &m, 3));
        let mut fixed: Text = "((".chars().collect();
        fixed.extend_from_slice(value);
        fixed.extend(" & ".chars());
        fixed.extend_from_slice(mask);
        fixed.extend(") != 0) & ".chars());
        fixed.extend_from_slice(test);
        let mut out = slice(&text, 0, cond_open + 1).to_vec();
        out.extend(fixed);
        out.extend_from_slice(slice_from(&text, cond_close - 1));
        text = out;
    }
    Some(if text != source { vec![(FAMILY.to_string(), text)] } else { vec![] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_flag_test_repairs.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
