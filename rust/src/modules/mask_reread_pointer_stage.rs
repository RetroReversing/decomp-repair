//! mask_reread_pointer_stage.py: a cell mask read twice from its table, the element pointer staged as `p = base; p += off;`.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::Regex;

const FAMILY: &str = "mask_reread_pointer_stage";
const I: &str = r"[A-Za-z_]\w*";
const E: &str = r"[^;{}]+?";

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => t[a..b].to_vec(), _ => vec![] }
}

fn full(pat: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(pat), &cs(r"\Z")], 0).match_at(t, 0)
}

fn paren(text: &[char]) -> Vec<char> {
    let t = strip(text);
    if full(&format!(r"{I}(?:\s*\([^;{{}}]*\))?"), t).is_some() { t.to_vec() } else {
        let mut o = cs("(");
        o.extend_from_slice(t);
        o.push(')');
        o
    }
}

fn second(test: &[char], mask: &[char]) -> Option<Vec<char>> {
    let test = strip(test);
    let mk: String = mask.iter().collect();
    let pats = [
        format!(r"\(\s*({I})\s*&\s*{mk}\s*\)"),
        format!(r"\(\s*{mk}\s*&\s*({I})\s*\)"),
        format!(r"{I}\s*\(\s*({I})\s*,\s*{mk}\s*\)"),
        format!(r"{I}\s*\(\s*{mk}\s*,\s*({I})\s*\)"),
    ];
    for p in &pats {
        if let Some(c) = full(p, test) { return Some(grp(test, &c, 1)); }
    }
    None
}

struct Site { start: usize, end: usize, p: Vec<char>, base: Vec<char>, off: Vec<char>, a: Vec<char>, load: Vec<char>, hi: Vec<char> }

fn heads() -> [(Regex, [usize; 7]); 2] {
    let head = rx(&[&cs(&format!(
        r"(?P<m>{I})\s*=\s*(?P<load>{E});\s*(?P<p>{I})\s*=\s*\((?P<base>{E})\)\s*\+\s*\((?P<off>{E})\);\s*if\s*\(\s*\(\s*(?P<a>{I})\s*&\s*(?P=m)\s*\)\s*&&\s*(?P<second>{E})\)\s*\{{"))], 0);
    let after = rx(&[&cs(&format!(
        r"(?P<p>{I})\s*=\s*\((?P<base>{E})\)\s*\+\s*\((?P<off>{E})\);\s*(?P<m>{I})\s*=\s*(?P<load>{E});\s*if\s*\(\s*\(\s*(?P<a>{I})\s*&\s*(?P=m)\s*\)\s*&&\s*(?P<second>{E})\)\s*\{{"))], 0);
    // group numbers: m, load, p, base, off, a, second
    [(head, [1, 2, 3, 4, 5, 6, 7]), (after, [4, 5, 1, 2, 3, 6, 7])]
}

fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let mut out: Vec<Site> = vec![];
    for (re, g) in heads() {
        for m in re.find_all(body) {
            let mask = grp(body, &m, g[0]);
            let load = grp(body, &m, g[1]);
            let p = grp(body, &m, g[2]);
            let base = grp(body, &m, g[3]);
            let off = grp(body, &m, g[4]);
            let a = grp(body, &m, g[5]);
            let hi = match second(&grp(body, &m, g[6]), &mask) { Some(h) => h, None => continue };
            if mask == p || mask == a || mask == hi { continue; }
            let wr = rx(&[&cs(r"\b"), &mask, &cs(r"\b")], 0);
            let reads = wr.find_all(body);
            let decl_re = rx(&[&cs(r"[ \t]*\w[\w\s\*]*\s$")], 0);
            let mut decl = 0;
            for r in &reads {
                let (rs, re_) = (r[0].unwrap(), r[1].unwrap());
                let ls = body[..rs].iter().rposition(|c| *c == '\n').map_or(0, |x| x + 1);
                let seg = &body[ls..rs];
                if decl_re.match_at(seg, 0).is_some() {
                    let rest = &body[re_..];
                    let mut k = 0;
                    while k < rest.len() && crate::scan::py_isspace(rest[k]) { k += 1; }
                    if k < rest.len() && rest[k] == ';' { decl += 1; }
                }
            }
            if reads.len() - decl != 3 || wr.search(&load, 0).is_some() { continue; }
            let mut cat = load.clone();
            cat.extend_from_slice(&base);
            cat.extend_from_slice(&off);
            if cat.windows(p.len().max(1)).any(|w| w == &p[..]) && !p.is_empty() { continue; }
            out.push(Site { start: span.0 + m[0].unwrap(), end: span.0 + m[1].unwrap(), p, base, off, a, load, hi });
        }
    }
    out.sort_by_key(|s| s.start);
    out
}

fn rewrite(s: &Site) -> Vec<char> {
    let load = paren(&s.load);
    let mut o = vec![];
    let mut add = |x: &[char]| o.extend_from_slice(x);
    add(&s.p); add(&cs(" = ")); add(strip(&s.base)); add(&cs("; ")); add(&s.p); add(&cs(" += ")); add(strip(&s.off));
    add(&cs("; if (("));
    add(&load); add(&cs(" & ")); add(&s.a); add(&cs(") && (")); add(&load); add(&cs(" & ")); add(&s.hi); add(&cs(")) {"));
    o
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let sites = sites(source, name);
    if sites.is_empty() { return vec![]; }
    let mut text = source.to_vec();
    for s in sites.iter().rev() { text.splice(s.start..s.end, rewrite(s)); }
    let mut out = vec![(FAMILY.to_string(), text)];
    if sites.len() > 1 {
        for s in &sites {
            let mut t = source[..s.start].to_vec();
            t.extend(rewrite(s));
            t.extend_from_slice(&source[s.end..]);
            out.push((FAMILY.to_string(), t));
        }
    }
    out.truncate(6);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_reread_pointer_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
