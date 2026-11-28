//! unit_term_product.py: `a * b + b` written back as `(a + 1.0f) * b`.
use super::csource::{blank, find};
use super::{cs, rx};
use std::collections::BTreeSet;

const FAMILY: &str = "unit_term_product";

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Option<Vec<char>> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => Some(t[a..b].to_vec()), _ => None }
}

fn floats(text: &[char]) -> BTreeSet<Vec<char>> {
    let re = rx(&[&cs(r"\b(?:f32|float)\s+([A-Za-z_]\w*(?:\s*,\s*[A-Za-z_]\w*)*)\s*[;,)=]")], 0);
    let mut names = BTreeSet::new();
    for m in re.find_all(text) {
        let g = grp(text, &m, 1).unwrap();
        for part in g.split(|c| *c == ',') {
            let mut p = part;
            while let Some((f, r)) = p.split_first() { if crate::scan::py_isspace(*f) { p = r } else { break } }
            while let Some((l, r)) = p.split_last() { if crate::scan::py_isspace(*l) { p = r } else { break } }
            names.insert(p.to_vec());
        }
    }
    names
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let fl = floats(&clean);
    let tail = r"(?![\w.]|\s*[*/\[(.]|\s*->)";
    let pre = r"(?<![\w.>*/)\]])";
    let form = rx(&[&cs(&format!(r"{pre}([A-Za-z_]\w*) \* ([A-Za-z_]\w*) \+ \2{tail}|{pre}([A-Za-z_]\w*) \* ([A-Za-z_]\w*) \+ \3{tail}"))], 0);
    let ret = rx(&[&cs(r"\breturn$")], 0);
    let hay = &clean[..span.1];
    let mut pairs: Vec<((Vec<char>, Vec<char>), Vec<(usize, usize, Vec<char>)>)> = vec![];
    let mut pos = span.0;
    while let Some(m) = form.search(hay, pos) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        pos = if end > start { end } else { end + 1 };
        let mut e = start;
        while e > span.0 && crate::scan::py_isspace(hay[e - 1]) { e -= 1; }
        let before = &hay[span.0..e];
        let ok = matches!(before.last(), Some('(' | ',' | '=' | ';' | '{')) || ret.search(before, 0).is_some();
        if ok {
            let (other, factor) = match grp(hay, &m, 1) {
                Some(o) => (o, grp(hay, &m, 2).unwrap()),
                None => (grp(hay, &m, 4).unwrap(), grp(hay, &m, 3).unwrap()),
            };
            if fl.contains(&other) && fl.contains(&factor) {
                let mut repl = cs("(");
                repl.extend(&other);
                repl.extend(cs(" + 1.0f) * "));
                repl.extend(&factor);
                let key = (other, factor);
                match pairs.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push((start, end, repl)),
                    None => pairs.push((key, vec![(start, end, repl)])),
                }
            }
        }
        if pos > hay.len() { break; }
    }
    let apply = |edits: &[&(usize, usize, Vec<char>)]| -> Vec<char> {
        let mut e: Vec<_> = edits.to_vec();
        e.sort_by(|a, b| b.0.cmp(&a.0));
        let mut out = source.to_vec();
        for (s, en, t) in e { out.splice(*s..*en, t.iter().copied()); }
        out
    };
    let mut sorted: Vec<_> = pairs.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let mut found: Vec<(String, Vec<char>)> = sorted.iter().map(|(_, e)| (FAMILY.to_string(), apply(&e.iter().collect::<Vec<_>>()))).collect();
    if pairs.len() > 1 {
        let all: Vec<_> = pairs.iter().flat_map(|(_, e)| e.iter()).collect();
        found.insert(0, (FAMILY.to_string(), apply(&all)));
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unit_term_product.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
