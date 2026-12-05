//! phantom_wide_drop.py: the unused `{ long long phantom_wide = x; }` blocks a search left behind, taken out.
use super::csource::{blank, find};
use super::{cs, rx};

const FAMILY: &str = "phantom_wide_drop";

fn is_blank(t: &[char]) -> bool { t.iter().all(|c| crate::scan::py_isspace(*c)) }

fn without(source: &[char], spans: &[(usize, usize)]) -> Vec<char> {
    let mut source = source.to_vec();
    let mut sorted = spans.to_vec();
    sorted.sort();
    sorted.reverse();
    for (mut first, mut last) in sorted {
        let line = source[..first].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let end = source[last..].iter().position(|c| *c == '\n').map_or(source.len(), |p| last + p);
        if is_blank(&source[line..first]) && is_blank(&source[last..end]) {
            first = line;
            last = (end + 1).min(source.len());
        } else {
            while last < source.len() && (source[last] == ' ' || source[last] == '\t') { last += 1; }
        }
        source.drain(first..last);
    }
    source
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let block = rx(&[&cs(r"\{\s*(?:(?:unsigned|signed)\s+)?(?:long\s+long|s64|u64)\s+phantom_\w+\s*=\s*[^;{}]*;\s*\}")], 0);
    let hay = &clean[..span.1];
    let mut spans = vec![];
    let mut pos = span.0;
    while let Some(m) = block.search(hay, pos) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        spans.push((a, b));
        pos = if b > a { b } else { b + 1 };
        if pos > hay.len() { break; }
    }
    if spans.is_empty() { return vec![]; }
    let mut result = vec![(FAMILY.to_string(), without(source, &spans))];
    if spans.len() > 1 {
        for one in &spans { result.push((FAMILY.to_string(), without(source, &[*one]))); }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "phantom_wide_drop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
