//! stored_pointer_read_repairs.py: a symbol read through the pointer that was just set to its address.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, splice, span};
use super::cs;

const FAMILY: &str = "stored_pointer_read";

type Text = Vec<char>;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut result = vec![];
    let set_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*&\s*({IDENT})\s*;"));
    let region = slice(&clean, opening, end);
    for set_ in finditer(&set_re, region, 0, region.len()) {
        let pointer: String = group(region, &set_, 1).iter().collect();
        let symbol: String = group(region, &set_, 2).iter().collect();
        let start = opening + set_[1].unwrap();
        // up to the next store to either, a call (it may change them), or the end of the function
        let pat = format!(
            r"(?<![\w.>])(?:{pointer}|{symbol})\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*(?:{pointer}|{symbol})\b|\b(?:{pointer}|{symbol})\s*(?:\+\+|--)|\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b){IDENT}\s*\(");
        let rest = slice(&clean, start, end);
        let limit = match re(&pat).search(rest, 0) { Some(m) => start + m[0].unwrap(), None => end };
        let area = slice(&clean, start, limit);
        let reads = re(&format!(r"(?<![\w.>&*])\b{symbol}\b")).find_all(area);
        if reads.is_empty() { continue; }
        let sym_len = symbol.chars().count();
        let mut ptr = cs("*");
        ptr.extend(pointer.chars());
        let edits: Vec<(usize, usize, Text)> = reads.iter().rev().map(|m| { let at = start + span(m, 0).0; (at, at + sym_len, ptr.clone()) }).collect();
        result.push((FAMILY.to_string(), splice(source.to_vec(), &edits)));
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_pointer_read_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
