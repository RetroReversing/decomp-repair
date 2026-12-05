//! default_neighbour_case.py: a `switch` whose `default:` arm also answers the value just below its lowest case, written
//! with that case label (`case m-1:` right before `default:`). One child per switch, at most `LIMIT`.
//! `None` from `variants`: Python raises or reads a number its own way (`int(text, 0)` of a decimal with a leading
//! zero, a non-ASCII digit, a value beyond `i128`): keep the Python.
use super::csource::{blank, find, rfind_char, strip};
use super::pattern_repairs::{close, finditer, group, py_int, re};

const FAMILY: &str = "default_neighbour_case";
const LIMIT: usize = 3;

type Text = Vec<char>;

/// `int(text, 0)` for the `0[xX]hex+` or `\d+` spellings the case pattern captures; `None` where Python raises or the
/// answer is not plain ASCII (Unicode digits) or beyond `i128`.
fn int0(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii()) {
        return None;
    }
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.len() > 1 && t[0] == '0' {
        return if t.iter().all(|&c| c == '0') { Some(0) } else { None };
    }
    py_int(t, 10)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let case = re(r"(?<![\w.])case\s+(0[xX][0-9a-fA-F]+|\d+)\s*:");
    let default_ = re(r"(?<![\w.])default\s*:");
    let switch = re(r"\bswitch\b");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&re(r"\bswitch\s*\([^{};]*\)\s*\{"), &clean, span.0, span.1) {
        let open_at = hit[1].unwrap() - 1;
        let Some(stop) = close(&clean, open_at, '{', '}') else { continue };
        let block = &clean[open_at + 1..(stop - 1).max(open_at + 1)];
        let mut values: Vec<i128> = vec![];
        for m in case.find_all(block) {
            values.push(int0(group(block, &m, 1))?);
        }
        let Some(default) = default_.search(block, 0) else { continue };
        if values.len() < 2 || switch.search(block, 0).is_some() {
            continue;
        }
        let low = *values.iter().min().unwrap();
        if low < 1 || values.contains(&(low - 1)) {
            continue;
        }
        let at = open_at + 1 + default[0].unwrap();
        let line_start = (rfind_char(source, '\n', at) + 1) as usize;
        let before = &source[line_start..at];
        let indent: Text = before.iter().take_while(|&&c| c == ' ' || c == '\t').cloned().collect();
        if !strip(before).is_empty() {
            continue;
        }
        let mut text: Text = source[..at].to_vec();
        text.extend(format!("case {}:\n", low - 1).chars());
        text.extend_from_slice(&indent);
        text.extend_from_slice(&source[at..]);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    Some(out.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_neighbour_case.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| {
            list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))
        })),
        _ => None,
    }
}
