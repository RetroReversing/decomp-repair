//! conversion_local_inline.py: a float converted to an integer local once, written as the conversion at each use.
use super::csource::find;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "conversion_local_inline";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";
const INT: &str = r"(?:unsigned\s+(?:char|short|int|long)|signed\s+(?:char|short|int|long)|[su](?:8|16|32|64)|char|short|int|long)";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `' '.join(type.split())`.
fn norm(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut i = 0;
    let mut first = true;
    while i < t.len() {
        if py_isspace(t[i]) {
            i += 1;
            continue;
        }
        let a = i;
        while i < t.len() && !py_isspace(t[i]) {
            i += 1;
        }
        if !first {
            out.push(' ');
        }
        first = false;
        out.extend_from_slice(&t[a..i]);
    }
    out
}

/// Python `s[:a] + new + s[b:]` (slice indexes clipped, `b` may be before `a`).
fn splice(s: &[char], a: usize, b: usize, new: &[char]) -> Text {
    join(&[&s[..a.min(s.len())], new, &s[b.min(s.len())..]])
}

fn word(name: &[char]) -> crate::pyre::Regex {
    rx(&[&cs(r"\b"), &escape(name), &cs(r"\b")], 0)
}

/// `variants(source, name, header='')`: `[(family, child)]`, at most 4.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let text = &source[span.0..span.1.min(source.len())];
    let Some(opening) = text.iter().position(|&c| c == '{') else { return vec![] };
    // _types
    let decl_re = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?:register[ \t]+)?(?P<type>(?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*)[ \t]+(?P<name>{ID})[ \t]*;[ \t]*\n"))], MULTILINE);
    let mut types: HashMap<Text, (Text, Option<Caps>)> = HashMap::new();
    for hit in decl_re.find_all(text) {
        let ty = norm(&text[hit[4].unwrap()..hit[5].unwrap()]);
        let nm = text[hit[6].unwrap()..hit[7].unwrap()].to_vec();
        types.insert(nm, (ty, Some(hit)));
    }
    let param_re = rx(&[&cs(&format!(r"\b(?P<type>{INT}|f32|f64|float|double)\s+(?P<name>{ID})\s*[,)]"))], 0);
    for hit in param_re.find_all(&text[..opening]) {
        let ty = norm(&text[hit[2].unwrap()..hit[3].unwrap()]);
        let nm = text[hit[4].unwrap()..hit[5].unwrap()].to_vec();
        types.entry(nm).or_insert((ty, None));
    }
    let int_re = rx(&[&cs(&format!(r"(?:{INT})\Z"))], 0);
    let is_int = |k: &[char]| int_re.match_at(k, 0).is_some();
    let is_float = |k: &[char]| ["f32", "f64", "float", "double"].iter().any(|f| k == &cs(f)[..]);
    let set_re = rx(&[&cs(&format!(r"(?m)^[ \t]*(?P<a>{ID})[ \t]*=[ \t]*(?:\([ \t]*(?P<cast>{INT})[ \t]*\)[ \t]*)?(?P<b>{ID})[ \t]*;[ \t]*\n"))], MULTILINE);
    // (set hit, decl hit, cast, b)
    let mut chosen: Vec<(Caps, Caps, Text, Text)> = vec![];
    for hit in set_re.find_all(text) {
        let a = text[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        let b = text[hit[6].unwrap()..hit[7].unwrap()].to_vec();
        if hit[0].unwrap() < opening || !types.contains_key(&a) || !types.contains_key(&b) || a == b {
            continue;
        }
        let (kind_a, decl) = &types[&a];
        let Some(decl) = decl else { continue };
        if !is_int(kind_a) || !is_float(&types[&b].0) {
            continue;
        }
        let assign_a = rx(&[&cs(r"\b"), &escape(&a), &cs(r"\s*=[^=]")], 0);
        let addr_a = rx(&[&cs(r"(?&)\s*"), &escape(&a), &cs(r"\b")], 0);
        if assign_a.find_all(text).len() != 1 || addr_a.search(text, 0).is_some() {
            continue;
        }
        let sets_re = rx(&[&cs(r"\b"), &escape(&b), &cs(r"\s*(?:=[^=]|[-+*/]=|\+\+|--)")], 0);
        let sets_b: Vec<usize> = sets_re.find_all(text).iter().map(|m| m[0].unwrap()).collect();
        let addr_b = rx(&[&cs(r"(?&)\s*"), &escape(&b), &cs(r"\b")], 0);
        if sets_b.iter().any(|&at| at > hit[0].unwrap()) || sets_b.len() > 1 || addr_b.search(text, 0).is_some() {
            continue;
        }
        let (ha, dn) = (hit[2].unwrap(), decl[6].unwrap());
        let uses = word(&a).find_all(text).into_iter().filter(|m| m[0].unwrap() != ha && m[0].unwrap() != dn).count();
        if uses == 0 {
            continue;
        }
        let cast = if hit[4].is_some() { text[hit[4].unwrap()..hit[5].unwrap()].to_vec() } else { kind_a.clone() };
        chosen.push((hit, decl.clone(), cast, b));
    }
    let mut groups: Vec<Vec<usize>> = vec![];
    if chosen.len() > 1 {
        groups.push((0..chosen.len()).collect());
    }
    for i in 0..chosen.len() {
        groups.push(vec![i]);
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for group in groups.into_iter().take(LIMIT) {
        let mut child = text.to_vec();
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for &gi in &group {
            let (hit, decl, cast, b) = &chosen[gi];
            let a = text[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            edits.push((hit[0].unwrap(), hit[1].unwrap(), vec![]));
            edits.push((decl[0].unwrap(), decl[1].unwrap(), vec![]));
            for u in word(&a).find_all(text) {
                if u[0].unwrap() != hit[2].unwrap() && u[0].unwrap() != decl[6].unwrap() {
                    edits.push((u[0].unwrap(), u[1].unwrap(), join(&[&cs("(("), cast, &cs(") "), b, &cs(")")])));
                }
            }
        }
        edits.sort();
        for (start, end, new) in edits.iter().rev() {
            child = splice(&child, *start, *end, new);
        }
        let item = (cs(FAMILY), join(&[&source[..span.0], &child, &source[span.1..]]));
        out.push(item);
    }
    let mut seen: Vec<(Text, Text)> = vec![];
    for it in out {
        if !seen.contains(&it) {
            seen.push(it);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "conversion_local_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
