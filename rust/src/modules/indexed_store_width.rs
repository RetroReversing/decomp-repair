//! indexed_store_width.py: a constant word store into a table scaled by two, written as the halfword store the target has.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, py_int, re, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "indexed_store_width";
const LIMIT: usize = 6;
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|long)";
const NUMBER: &str = r"(?:0x[0-9a-fA-F]+|\d+)";

/// `int(text, 0)` for `NUMBER`. `Err`: Python raises (a decimal with a leading zero and a nonzero digit);
/// `Ok(None)`: the value is beyond 128 bits (so above 0xFFFF).
fn int0(t: &[char]) -> Result<Option<i128>, ()> {
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return Ok(py_int(&t[2..], 16));
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return Err(());
    }
    Ok(py_int(t, 10))
}

/// `variants(source, name, asm)`. `None`: Python's `int(.., 0)` raises on a constant such as `010`: keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let store = re(r"\b(sw|sh)\s+\$\w+\s*,\s*(?:-?(?:0x[0-9a-fA-F]+|\d+)|%lo\([^)]*\))?\(\s*\$(\w+)\s*\)");
    let stores: Vec<(Text, Text)> = finditer(&store, asm, 0, asm.len()).iter().map(|m| (group(asm, m, 1).to_vec(), group(asm, m, 2).to_vec())).collect();
    if !stores.iter().any(|(op, _)| *op == cs("sh")) {
        return Some(vec![]);
    }
    let words = stores.iter().any(|(op, base)| *op == cs("sw") && *base != cs("sp") && *base != cs("fp"));
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    let scale = re(r"\*\s*2\b|\b2\s*\*|<<\s*1\b");
    let head = re(&format!(r"\*\s*\(\s*\(?\s*({WORD})\s*\*\s*\)"));
    let tail_re = re(&format!(r"\s*\)?\s*=\s*({NUMBER})\s*;"));
    let mut sites: Vec<(usize, usize, &str)> = vec![];
    for m in finditer(&head, region, 0, region.len()) {
        let mut at = sp.0 + m[1].unwrap();
        while at < clean.len() && py_isspace(clean[at]) {
            at += 1;
        }
        let end = if at < clean.len() && clean[at] == '(' { close_paren(&clean, at) } else { None };
        let Some(end) = end else { continue };
        let rest = slice_from(&clean, end);
        let Some(tail) = tail_re.match_at(rest, 0) else { continue };
        let Ok(value) = int0(group(rest, &tail, 1)) else { return None };
        if value.map_or(true, |v| v > 0xFFFF) {
            continue;
        }
        if scale.search(slice(&clean, at, end), 0).is_none() && words {
            continue;
        }
        let (ts, te) = span(&m, 1);
        let kind = if value.unwrap() > 0x7FFF { "u16" } else { "s16" };
        sites.push((sp.0 + ts, sp.0 + te, kind));
    }
    if sites.is_empty() {
        return Some(vec![]);
    }
    let apply = |chosen: &[(usize, usize, &str)]| -> Text {
        let mut text = source.to_vec();
        for (a, b, new) in chosen.iter().rev() {
            let mut t = text[..*a].to_vec();
            t.extend(cs(new));
            t.extend_from_slice(&text[*b..]);
            text = t;
        }
        text
    };
    let mut result = vec![apply(&sites)];
    if sites.len() > 1 {
        for site in sites.iter().take(LIMIT) {
            result.push(apply(&[*site]));
        }
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for t in result {
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "indexed_store_width.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
