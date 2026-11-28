//! load_pair_repairs.py: bounded paired volatile-load scheduling hypotheses.
use super::csource::{blank, find};
use super::{cs, rx};

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => t[a..b].to_vec(), _ => vec![] }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let opening = match clean[span.0..span.1].iter().position(|c| *c == '{') { Some(p) => span.0 + p, None => return vec![] };
    if clean[opening..span.1].contains(&'#') { return vec![]; }
    let body = &clean[opening..span.1];
    let load = |d: &str, t: &str, a: &str| format!(
        r"(?P<{d}>[A-Za-z_]\w*)\s*=\s*\(?\s*\*\s*\(\s*(?P<{t}>[su](?:8|16|32)|unsigned\s+(?:char|short|int)|char|short|int)\s*\*\s*\)\s*\((?P<{a}>[^;{{}}]+)\)\s*\)?\s*;");
    let pat = format!("{}\\s*{}", load("a", "ta", "pa"), load("b", "tb", "pb"));
    let pattern = rx(&[&cs(&pat)], 0);
    let bad = rx(&[&cs(r"\+\+|--|[=;,?:]|\b[A-Za-z_]\w*\s*\(")], 0);
    let tail_ok = rx(&[&cs(r"\s*(?:[A-Za-z_]\w*\s*=\s*[^;{}()]+;\s*)?if\s*\(")], 0);
    let mut out = vec![];
    for m in pattern.find_all(body) {
        let (a, b) = (grp(body, &m, 1), grp(body, &m, 4));
        let mut pp = grp(body, &m, 3);
        pp.extend(grp(body, &m, 6));
        if a == b || bad.search(&pp, 0).is_some() { continue; }
        let end = m[1].unwrap();
        let tail = &body[end..(end + 160).min(body.len())];
        if tail_ok.match_at(tail, 0).is_none() { continue; }
        let mut text = source.to_vec();
        for g in [5usize, 2] {
            let at = opening + m[2 * g].unwrap();
            text.splice(at..at, "volatile ".chars());
        }
        out.push(text);
        if out.len() >= 4 { break; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_pair_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |t| s(t))),
        _ => None,
    }
}
