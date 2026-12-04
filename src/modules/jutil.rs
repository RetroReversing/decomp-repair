//! Small helpers the wave-3-J module twins share: `finditer(text, pos, endpos)`, lenient Python slices, group access by
//! name, `int(s, 0)` for the digit forms the patterns admit, and the argument decoding of an optional string.
use crate::pyre::Regex;

/// Python `text[a:b]` (indexes already non-negative, clipped as Python clips).
pub fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(t.len());
    if a >= b { &[] } else { &t[a..b] }
}

pub fn join(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `pattern.finditer(text, lo, hi)`: matches in `text[..hi]` from `lo` (a negative `lo` is 0; lookbehind sees before `lo`,
/// lookahead and `$` stop at `hi`, as with `endpos`).
pub fn finditer(re: &Regex, t: &[char], lo: isize, hi: usize) -> Vec<Vec<Option<usize>>> {
    let hi = hi.min(t.len());
    let t = &t[..hi];
    let (mut out, mut pos, mut adv) = (vec![], lo.max(0) as usize, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

pub fn group<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// Group `name` of match `c` (None when it did not take part).
pub fn named<'a>(re: &Regex, t: &'a [char], c: &[Option<usize>], name: &str) -> Option<&'a [char]> {
    group(t, c, re.names[name])
}

pub fn named_span(re: &Regex, c: &[Option<usize>], name: &str) -> Option<(usize, usize)> {
    let n = re.names[name];
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some((a, b)),
        _ => None,
    }
}

/// `int(s, 0)` for `0[xX]hex+` or digits. `None`: Python raises (`int('010', 0)`) or the value does not fit u128
/// (the caller answers `ni`).
pub fn int0(s: &[char]) -> Option<u128> {
    let st: String = s.iter().collect();
    if st.len() >= 2 && (st.starts_with("0x") || st.starts_with("0X")) {
        return u128::from_str_radix(&st[2..], 16).ok();
    }
    if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') {
        return None;
    }
    st.parse::<u128>().ok()
}

/// An optional string argument: `none` or its text.
pub fn opt_text(a: &str) -> Option<Vec<char>> {
    if a == "none" { None } else { Some(super::fmt::text(a)) }
}

pub fn variants_out(r: Option<Vec<(Vec<char>, Vec<char>)>>) -> String {
    use super::fmt::*;
    r.map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))
}
