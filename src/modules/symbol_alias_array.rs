//! symbol_alias_array.py: a pointer local that only ever names one symbol, written as the array that symbol was.
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "symbol_alias_array";
const LIMIT: usize = 8;
const I: &str = r"[A-Za-z_]\w*";

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `_inlined(source, name)`.
fn inlined(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 { return vec![]; }
    let alias = re_m(&format!(r"^[ \t]*({I})\s*\*\s*({I})\s*=\s*&\s*({I})\s*;[ \t]*\n"));
    let mut result = vec![];
    for hit in finditer(&alias, &clean, opening, end) {
        let (hs, he) = span(&hit, 0);
        let kind = group(&clean, &hit, 1);
        let local = group(&clean, &hit, 2);
        let symbol = group(&clean, &hit, 3);
        let (k, l, s) = (esc(kind), esc(local), esc(symbol));
        let decl = re_m(&format!(r"^[ \t]*extern\s+{k}\s+({s})\s*;"));
        let before = &clean[..sp.0];
        let Some(declared) = decl.search(before, 0) else { continue };
        let (ds, de) = (declared[0].unwrap(), declared[1].unwrap());
        let d1_end = declared[3].unwrap();
        let mut rest = clean[opening..hs].to_vec();
        rest.extend_from_slice(slice(&clean, he, end));
        let mod_re = re(&format!(r"(?<![\w.>]){l}\s*(?:=(?!=)|\+\+|--|[-+&|^]=)|(?:\+\+|--|(?&))\s*{l}\b"));
        if mod_re.search(&rest, 0).is_some() { continue; }
        let mut outside = clean[..ds].to_vec();
        outside.extend_from_slice(slice(&clean, de, sp.0));
        outside.extend_from_slice(slice_from(&clean, end + 1));
        if re(&format!(r"\b{s}\b")).search(&outside, 0).is_some() { continue; }
        let mut body = source[opening..hs].to_vec();
        body.extend_from_slice(slice(source, he, end));
        let mut repl: Text = symbol.to_vec();
        repl.extend(cs("[0]"));
        body = sub(&re(&format!(r"(?<![\w.>&]){s}\b")), &body, &repl);
        body = sub(&re(&format!(r"(?&)\s*{s}\b")), &body, symbol);
        body = sub(&re(&format!(r"(?<![\w.>]){l}\b")), &body, symbol);
        let mut head = source[..d1_end].to_vec();
        head.extend(cs("[]"));
        head.extend_from_slice(slice(source, d1_end, opening));
        head.extend(body);
        head.extend_from_slice(slice_from(source, end));
        result.push(head);
    }
    result
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = inlined(source, name).into_iter().map(|t| (FAMILY.to_string(), t)).collect();
    let stripped = super::scaffold_strip::plain(source, name, &[])?;
    if let Some(st) = stripped {
        if st != source {
            result.extend(inlined(&st, name).into_iter().map(|t| (FAMILY.to_string(), t)));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_alias_array.variants" => variants(&text(a[0]), &text(a[1])).map(|v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
