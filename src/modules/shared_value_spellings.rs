//! shared_value_spellings.py: m2c spellings of values cse shares (inlined `V = E * K;` products, `v = *p; ... *p = v + d;` compound adds).
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const PRODUCT: &str = "product_local_inline";
const FIELD_FAMILY: &str = "loaded_field_compound";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const FIELD: &str = r"\*\s*\(\s*\(\s*([su](?:8|16|32))\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*(P)\s*\)\s*\+\s*(O)\s*\)\s*\)";

/// `_span`: `(position of the body's `{`, end of the function)`.
fn body_span(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*\{")], 0).search(&clean[sp.0..sp.1], 0)?;
    Some((sp.0 + head[1].unwrap() - 1, sp.1))
}

fn sx(x: &[char]) -> String { x.iter().collect() }

fn mention(name: &[char]) -> Regex { rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0) }

fn written(name: &[char], text: &[char]) -> bool {
    let e = sx(&escape(name));
    rx(&[&cs(&format!(r"(?<![\w.>]){e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"))], 0).search(text, 0).is_some()
        || rx(&[&cs(&format!(r"(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)|(?&)\s*{e}\b"))], 0).search(text, 0).is_some()
}

fn declaration(var: &[char]) -> Regex {
    rx(&[&cs(r"^[ \t]*(?:[su](?:8|16|32)|int|unsigned int|short|char)[ \t]+"), &escape(var), &cs(r"[ \t]*;[ \t]*\n")], MULTILINE)
}

struct Site { start: usize, end: usize, var: Vec<char>, uses: Vec<usize>, text: Vec<char> }

fn products(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(sp) = body_span(source, name) else { return vec![] };
    let clean = blank(source);
    let body = &clean[sp.0..sp.1];
    let pat = rx(&[&cs(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\*\s*({NUMBER})\s*;[ \t]*\n"))], MULTILINE);
    let mut out = vec![];
    for hit in finditer(&pat, &clean, sp.0, sp.1) {
        let (var, e, k) = (grp(&clean, &hit, 2).unwrap(), grp(&clean, &hit, 3).unwrap(), grp(&clean, &hit, 4).unwrap());
        if var == e || declaration(var).search(body, 0).is_none() { continue; }
        let ev = sx(&escape(var));
        let sets = rx(&[&cs(&format!(r"(?<![\w.>]){ev}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"))], 0).find_all(body).len();
        if sets != 1 || rx(&[&cs(&format!(r"(?&)\s*{ev}\b"))], 0).search(body, 0).is_some() { continue; }
        let (hs, he) = span(&hit, 0);
        let uses: Vec<usize> = finditer(&mention(var), &clean, he, sp.1).iter().map(|c| c[0].unwrap()).collect();
        let Some(&lastu) = uses.last() else { continue };
        if written(e, &clean[he..lastu]) { continue; }
        out.push(Site { start: hs, end: he, var: var.to_vec(), uses, text: join(&[&cs("("), e, &cs(" * "), k, &cs(")")]) });
    }
    out
}

fn inline(source: &[char], sites: &[&Site], name: &[char]) -> Vec<char> {
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for st in sites {
        edits.push((st.start, st.end, vec![]));
        for &at in &st.uses { edits.push((at, at + st.var.len(), st.text.clone())); }
    }
    edits.sort();
    let mut source = source.to_vec();
    for (a, b, t) in edits.iter().rev() { source = join(&[&source[..*a], t, &source[*b..]]); }
    let mut sp = body_span(&source, name);
    for st in sites {
        if let Some(p) = sp {
            if finditer(&mention(&st.var), &blank(&source), p.0, p.1).len() == 1 {
                source = sub(&declaration(&st.var), &[], &source, 1);
                sp = body_span(&source, name);
            }
        }
    }
    source
}

fn field_pattern(p: &[char], o: &[char], t: &[char]) -> String {
    let _ = t;
    FIELD.replacen("([su](?:8|16|32))", &sx(&escape(t)), 1).replacen("(P)", &format!("(?:{})", sx(&escape(p))), 1).replacen("(O)", &format!("(?:{})", sx(&escape(o))), 1)
}

fn fields(source: &[char], name: &[char]) -> Vec<(usize, usize, Vec<char>)> {
    let Some(sp) = body_span(source, name) else { return vec![] };
    let clean = blank(source);
    let load_src = FIELD.replacen("(P)", &format!("({IDENT})"), 1).replacen("(O)", &format!("({NUMBER})"), 1);
    let load = rx(&[&cs(&format!(r"(?<![\w.>])({IDENT})\s*=\s*{load_src}\s*;"))], 0);
    let mut out = vec![];
    for hit in finditer(&load, &clean, sp.0, sp.1) {
        let (v, t, p, o) = (grp(&clean, &hit, 1).unwrap(), grp(&clean, &hit, 2).unwrap(), grp(&clean, &hit, 3).unwrap(), grp(&clean, &hit, 4).unwrap());
        let field = field_pattern(p, o, t);
        let store = rx(&[&cs(&format!(r"{field}\s*=\s*\(\s*{}\s*\)\s*\(\s*{}\s*\+\s*({IDENT}|{NUMBER})\s*\)\s*;", sx(&escape(t)), sx(&escape(v))))], 0);
        let end = sp.1.min(clean.len());
        let Some(m) = store.search_from(&clean[..end], hit[1].unwrap(), false) else { continue };
        let (ms, me) = span(&m, 0);
        let between = &clean[hit[1].unwrap()..ms];
        let d = grp(&clean, &m, 1).unwrap();
        if written(p, between) || written(v, between) || d == v || d == p { continue; }
        let wr = rx(&[&cs(&format!(r"{field}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"))], 0);
        if wr.search(between, 0).is_some() { continue; }
        let text = &source[ms..me];
        let eq = text.iter().position(|&c| c == '=').unwrap();
        let lhs = rstrip(&text[..eq]);
        out.push((ms, me, join(&[lhs, &cs(" += "), d, &cs(";")])));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(&str, Vec<char>)> = vec![];
    let sites = products(source, name);
    if sites.len() > 1 { out.push((PRODUCT, inline(source, &sites.iter().collect::<Vec<_>>(), name))); }
    for st in &sites { out.push((PRODUCT, inline(source, &[st], name))); }
    for (a, b, t) in fields(source, name) { out.push((FIELD_FAMILY, join(&[&source[..a], &t, &source[b..]]))); }
    let mut unique: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (f, child) in out {
        if child != source && !unique.iter().any(|(_, c)| *c == child) { unique.push((cs(f), child)); }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_value_spellings.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
