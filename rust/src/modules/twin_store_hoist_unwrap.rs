//! twin_store_hoist_unwrap.py: a second store of the same value moved up beside its first, and one-shot
//! `do { } while (0)` scopes dropped. Complete for every argument except a literal outside `i128` (`ni`).
use super::csource::{blank, rfind_str};
use super::integer_repair_support::{address_taken, edit, integer, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, slice, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const LIMIT: usize = 6;
const WIDTH: [(&str, i128); 10] = [("s8", 1), ("u8", 1), ("char", 1), ("s16", 2), ("u16", 2), ("short", 2), ("s32", 4), ("u32", 4), ("int", 4), ("f32", 4)];
const KEYWORD: [&str; 8] = ["sizeof", "unsigned", "signed", "char", "short", "int", "long", "void"];

fn g(t: &[char]) -> String { t.iter().collect() }
fn width(t: &[char]) -> i128 { WIDTH.iter().find(|(n, _)| g(t) == *n).unwrap().1 }

fn store_regex() -> Regex {
    let types: Vec<&str> = WIDTH.iter().map(|w| w.0).collect();
    re(&format!(
        r"\*\s*\(\s*\(\s*(?P<type>{})\s*\*\s*\)\s*\(\s*(?P<base>{IDENT})\s*\+\s*(?P<offset>{NUMBER})\s*\)\s*\)\s*=\s*(?P<value>[^;{{}}=]+?)\s*;",
        types.join("|")))
}

/// A store match: whole span plus the four groups' spans.
#[derive(Clone)]
struct Store { start: usize, end: usize, typ: (usize, usize), base: (usize, usize), offset: (usize, usize), value: (usize, usize) }

fn stores(part: &View, store: &Regex) -> Vec<Store> {
    finditer(store, &part.clean, part.opening + 1, part.end).iter().map(|m| Store {
        start: m[0].unwrap(), end: m[1].unwrap(), typ: span(m, 1), base: span(m, 2), offset: span(m, 3), value: span(m, 4) }).collect()
}

fn runs(part: &View, store: &Regex) -> Vec<Vec<Store>> {
    let (mut found, mut current): (Vec<Vec<Store>>, Vec<Store>) = (vec![], vec![]);
    let mut last: Option<usize> = None;
    for hit in stores(part, store) {
        let joined = match last {
            Some(l) => part.clean[l..hit.start].iter().all(|&c| py_isspace(c) || c == ';'),
            None => false,
        };
        if !current.is_empty() && joined {
            current.push(hit.clone());
        } else {
            if current.len() > 1 { found.push(std::mem::take(&mut current)); }
            current = vec![hit.clone()];
        }
        last = Some(hit.end);
    }
    if current.len() > 1 { found.push(current); }
    found
}

fn split_ws(t: &[char]) -> Text {
    let mut out = vec![];
    for (i, w) in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).enumerate() {
        if i > 0 { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

fn plain_value(part: &View, name: &[char], value: &[char]) -> bool {
    if value.iter().any(|c| "*[]".contains(*c) || *c == '.') || value.windows(2).any(|w| w == ['-', '>']) || re(&format!(r"{IDENT}\s*\(")).search(value, 0).is_some() {
        return false;
    }
    let idents: BTreeSet<Text> = re(IDENT).find_all(value).iter().map(|m| group(value, m, 0).to_vec()).collect();
    for ident in idents {
        let word = g(&ident);
        if KEYWORD.contains(&word.as_str()) || WIDTH.iter().any(|w| w.0 == word) { continue; }
        let r = rfind_str(&part.clean, name, part.opening);
        let from = if r < 0 { part.clean.len().saturating_sub(1) } else { r as usize };
        let scope = slice(&part.clean, from, part.end);
        let declared = re(&format!(r"(?:^|[;{{(,])\s*(?:[A-Za-z_]\w*\s+)+\**\s*{}\s*[;,=)\[]", g(&escape(&ident)))).search(scope, 0).is_some();
        if !declared || address_taken(part.body(), &ident) { return false; }
    }
    true
}

fn disjoint(clean: &[char], a: &Store, b: &Store) -> Option<bool> {
    let (x, y) = (integer(&clean[a.offset.0..a.offset.1])?, integer(&clean[b.offset.0..b.offset.1])?);
    Some(x + width(&clean[a.typ.0..a.typ.1]) <= y || y + width(&clean[b.typ.0..b.typ.1]) <= x)
}

/// `None`: an offset literal beyond `i128` (Python's integers are unbounded).
fn hoists(source: &[char], part: &View, name: &[char]) -> Option<Vec<Text>> {
    let store = store_regex();
    let clean = &part.clean;
    let mut found: Vec<Text> = vec![];
    for run in runs(part, &store) {
        for (i, first) in run.iter().enumerate() {
            let value = split_ws(&clean[first.value.0..first.value.1]);
            if !plain_value(part, name, &value) { continue; }
            for j in i + 2..run.len() {
                let twin = &run[j];
                if split_ws(&clean[twin.value.0..twin.value.1]) != value || clean[twin.base.0..twin.base.1] != clean[first.base.0..first.base.1]
                    || clean[twin.typ.0..twin.typ.1] != clean[first.typ.0..first.typ.1] || !disjoint(clean, first, twin)? { continue; }
                let mut all = true;
                for m in &run[i + 1..j] {
                    if !(clean[m.base.0..m.base.1] == clean[first.base.0..first.base.1] && disjoint(clean, m, twin)? && disjoint(clean, m, first)?) { all = false; break; }
                }
                if !all { continue; }
                let text = source[twin.start..twin.end].to_vec();
                let mut ins = vec!['\n'];
                ins.extend(text);
                let e: Vec<Edit> = vec![(twin.start, twin.end, vec![]), (first.end, first.end, ins)];
                let out = edit(source, &e);
                if !found.contains(&out) { found.push(out); }
            }
        }
    }
    found.truncate(LIMIT);
    Some(found)
}

fn unwrap_scopes(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let mut edits: Vec<Edit> = vec![];
    let control = re(r"\b(?:break|continue|goto|case|default)\b");
    let tail_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    let region = slice(&part.clean, part.opening, part.end);
    for w in finditer(&re(r"\bdo\s*\{"), region, 0, region.len()) {
        let opening = part.opening + w[1].unwrap() - 1;
        let Some(end) = close(&part.clean, opening, '{', '}') else { continue };
        if end == 0 { continue; }
        if let Some(t) = tail_re.match_at(slice(&part.clean, end, part.clean.len()), 0) {
            if control.search(&blank(slice(&part.clean, opening + 1, end - 1)), 0).is_none() {
                edits.push((part.opening + w[0].unwrap(), opening, vec![]));
                edits.push((end, end + t[1].unwrap(), vec![]));
            }
        }
    }
    edit(source, &edits)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut push = |o: &mut Vec<(Text, Text)>, f: &str, t: Text| { let x = (cs(f), t); if !o.contains(&x) { o.push(x); } };
    for moved in hoists(source, &part, name)? {
        push(&mut out, "twin_store_hoist", moved.clone());
        let unwrapped = unwrap_scopes(&moved, name);
        if unwrapped != moved { push(&mut out, "twin_store_hoist_unwrap", unwrapped); }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "twin_store_hoist_unwrap.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
