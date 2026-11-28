//! negated_narrow_cast.py: m2c's `(s16) -M2C_FIELD(p, s16 *, 0) >> 1` loses its cast.
use super::csource::{blank, find};
use super::{cs, rx};

const FAMILY: &str = "negated_narrow_cast";

/// `variants(source, name)`: every cast site at once, then (with more than one) each alone.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let re = rx(&[&cs(r"\(\s*(?P<type>s8|s16)\s*\)\s*(?=-\s*M2C_FIELD\s*\([^()]*?,\s*(?P=type)\s*\*\s*,[^()]*\)\s*\)?\s*>>)")], 0);
    // `finditer(text, pos, endpos)`: the text ends at `endpos` for the engine
    let clean = blank(source);
    let end = hi.min(clean.len());
    let view = &clean[..end];
    let mut spans = vec![];
    let (mut pos, mut adv) = (lo, false);
    while let Some(c) = re.search_from(view, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        spans.push((s, e));
    }
    if spans.is_empty() {
        return vec![];
    }
    let without = |drop: &[(usize, usize)]| -> Vec<char> {
        let mut text = source.to_vec();
        let mut d = drop.to_vec();
        d.sort();
        d.reverse();
        for (a, b) in d {
            text.drain(a..b);
        }
        text
    };
    let mut out = vec![(cs(FAMILY), without(&spans))];
    if spans.len() > 1 {
        for s in &spans {
            out.push((cs(FAMILY), without(&[*s])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "negated_narrow_cast.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
