//! address_indexed_global.py: convert `extern T sym;` + `(&sym)[i]` + plain `sym` uses into `extern T sym[];` +
//! `sym[i]` + `sym[0]` when `sym` is not used outside the function and never has its address taken plainly.
//! `variants(source, name)` is infallible.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, Edit};
use super::wave3_m_util::find_ch;
use super::wave10_p_util::{gn, gspan};
use crate::pyre::Regex;
use std::collections::BTreeMap;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "address_indexed_global";
const IDENT: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn declared_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re_m(&format!(
            r"^[ \t]*extern[ \t]+(?P<type>{IDENT}(?:[ \t]+{IDENT})?[ \t]*\**)[ \t]*(?<![\w])(?P<name>{IDENT})(?P<end>[ \t]*;)"
        ))
    })
}
fn taken_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\(\s*&\s*(?P<name>{IDENT})\s*\)\s*(?=\[)")))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let t_re = taken_re();
    let mut indexed: BTreeMap<Text, Vec<Vec<Option<usize>>>> = BTreeMap::new();
    for hit in finditer(t_re, &clean, opening, end) {
        let sym = gn(&clean, &hit, t_re, "name");
        indexed.entry(sym).or_default().push(hit);
    }
    if indexed.is_empty() {
        return vec![];
    }
    let d_re = declared_re();
    let mut edits: Vec<Edit> = vec![];
    for declared in d_re.find_all(&clean) {
        let symbol = gn(&clean, &declared, d_re, "name");
        let Some(taken_hits) = indexed.get(&symbol) else { continue };
        let decl_start = declared[0].unwrap();
        if opening <= decl_start && decl_start < end {
            continue;
        }
        let decl_name_start = gspan(&declared, d_re, "name").unwrap().0;
        let decl_end_start = gspan(&declared, d_re, "end").unwrap().0;
        let word = re(&format!(r"(?<![\w.>])(?<!->){}(?!\w)", st(&symbol)));
        let mut taken: BTreeMap<usize, (usize, usize)> = BTreeMap::new();
        for hit in taken_hits {
            taken.insert(gspan(hit, t_re, "name").unwrap().0, (hit[0].unwrap(), hit[1].unwrap()));
        }
        let outside = word.find_all(&clean).into_iter().any(|u| {
            let us = u[0].unwrap();
            !(opening <= us && us < end) && us != decl_name_start
        });
        let plain: Vec<Vec<Option<usize>>> = finditer(&word, &clean, opening, end)
            .into_iter()
            .filter(|u| !taken.contains_key(&u[0].unwrap()))
            .collect();
        let bad_amp = plain.iter().any(|u| {
            let r = rstrip(&clean[..u[0].unwrap()]);
            r.ends_with(&['&']) && !r.ends_with(&['&', '&'])
        });
        if outside || bad_amp {
            continue;
        }
        edits.push((decl_end_start, decl_end_start, cs("[]")));
        for &(hs, he) in taken.values() {
            edits.push((hs, he, symbol.clone()));
        }
        for u in plain {
            let ue = u[1].unwrap();
            edits.push((ue, ue, cs("[0]")));
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    edits.sort();
    edits.reverse();
    let mut text = source.to_vec();
    for (start, stop, rep) in edits {
        let mut out = Vec::with_capacity(text.len() + rep.len());
        out.extend_from_slice(&text[..start]);
        out.extend_from_slice(&rep);
        out.extend_from_slice(&text[stop..]);
        text = out;
    }
    vec![(FAMILY.to_string(), text)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_indexed_global.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
