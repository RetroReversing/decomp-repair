//! param_copy_halfword.py: word parameters that reach a call only through a `& 0xFFFF` copy are declared `u16`
//! together with their copies.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, split_args};
use super::pattern_repairs::close_paren;
use super::wave3_m_util::{finditer, fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Edit = (usize, usize, Text);
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|unsigned)";
const MASK: &str = r"(?:0[xX][Ff]{4}\b|65535\b)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn string(t: &[char]) -> String {
    t.iter().collect()
}

/// Insert or overwrite `key` in an insertion-ordered dict.
fn put<V>(d: &mut Vec<(Text, V)>, key: Text, v: V) {
    match d.iter_mut().find(|(k, _)| *k == key) {
        Some(e) => e.1 = v,
        None => d.push((key, v)),
    }
}

/// `variants(source, name)`: `[(family, new_source)]`, one or two.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let s1c = s1.min(clean.len());
    let opening = clean[s0.min(s1c)..s1c].iter().position(|&c| c == '{').map(|p| p + s0);
    let head = opening.and_then(|o| re(&format!(r"\b{}\s*\(", string(&escape(name)))).search(&clean[s0..o], 0));
    let Some(head) = head else { return vec![] };
    let opening = opening.unwrap();
    if clean[opening..s1c].contains(&'#') {
        return vec![];
    }
    let start = s0 + head[1].unwrap() - 1;
    let end = match close_paren(&clean, start) {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let mut params: Vec<(Text, (usize, usize))> = vec![];
    let float = re(r"\b(?:f32|f64|float|double|long\s+long|s64|u64)\b");
    for (a, b) in split_args(&clean[start + 1..end - 1]) {
        let (low, high) = (start + 1 + a, start + 1 + b);
        if float.search(&clean[low..high], 0).is_some() {
            return vec![];
        }
        if let Some(d) = fullmatch(&[&cs(&format!(r"\s*({WORD})\s+({IDENT})\s*"))], 0, &clean[low..high]) {
            let (ts, te) = span(&d, 1);
            put(&mut params, grp(&clean[low..high], &d, 2).unwrap().to_vec(), (low + ts, low + te));
        }
    }
    let body = &clean[opening..s1c];
    let mut locals: Vec<(Text, (usize, usize))> = vec![];
    let decl = rx(&[&cs(&format!(r"^[ \t]*({WORD})\s+({IDENT})\s*;"))], MULTILINE);
    for hit in decl.find_all(body) {
        let (ts, te) = span(&hit, 1);
        put(&mut locals, grp(body, &hit, 2).unwrap().to_vec(), (opening + ts, opening + te));
    }
    let (mut edits, mut copied): (Vec<Edit>, Vec<Text>) = (vec![], vec![]);
    let mut wide: BTreeSet<Text> = BTreeSet::new();
    for (local, place) in &locals {
        let l = string(local);
        let sources: Vec<&Text> = params
            .iter()
            .map(|(p, _)| p)
            .filter(|p| re(&format!(r"(?<![\w.>]){l}\s*=\s*{}\s*;", string(p))).search(body, 0).is_some())
            .collect();
        let masked = finditer(&re(&format!(r"(?<=[(,])\s*({l}\s*&\s*{MASK})(?=\s*[,)])")), body, 0, body.len());
        if sources.len() != 1 || masked.is_empty() {
            continue;
        }
        if re(&format!(r"[(,]\s*{l}\s*[,)]")).search(body, 0).is_some() {
            continue;
        }
        copied.push(local.clone());
        wide.insert(sources[0].clone());
        edits.push((place.0, place.1, cs("u16")));
        for m in &masked {
            let (a, b) = span(m, 1);
            edits.push((opening + a, opening + b, local.clone()));
        }
    }
    if copied.is_empty() {
        return vec![];
    }
    let mut sums: Vec<Edit> = vec![];
    for local in &copied {
        let l = string(local);
        for hit in finditer(&re(&format!(r"(?<![\w.>]){l}\s*\+=\s*({IDENT})\s*;")), body, 0, body.len()) {
            let p = grp(body, &hit, 1).unwrap().to_vec();
            if params.iter().any(|(k, _)| *k == p) {
                let text = format!("{l} = {} + {l};", string(&p));
                wide.insert(p);
                sums.push((opening + hit[0].unwrap(), opening + hit[1].unwrap(), cs(&text)));
            }
        }
    }
    for p in &wide {
        let place = params.iter().find(|(k, _)| k == p).unwrap().1;
        edits.push((place.0, place.1, cs("u16")));
    }
    let mut result = vec![("param_copy_halfword".to_string(), edit(source, &edits))];
    if !sums.is_empty() {
        let mut more = edits.clone();
        more.extend(sums);
        result.push(("param_copy_halfword".to_string(), edit(source, &more)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_copy_halfword.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
