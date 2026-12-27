//! Small helpers the wave-3 batch I twins share: Python's `find`/`rfind` with bounds, `finditer(text, pos, endpos)`,
//! strip, clamped slices and the pattern compiler for a literal written as `&str`.
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

pub type Text = Vec<char>;

/// Compile a literal pattern.
#[track_caller]
pub fn re(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}

/// `t[a:b]` for non-negative a, b (clamped, empty when b < a).
pub fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let a = a.min(t.len());
    let b = b.min(t.len());
    if b < a { &[] } else { &t[a..b] }
}

/// `t[a:]`.
pub fn from(t: &[char], a: usize) -> &[char] {
    sl(t, a, usize::MAX)
}

/// `t.find(ch, lo, hi)` (-1 when absent), lo and hi non-negative.
pub fn find_ch(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    let mut i = lo;
    while i < hi {
        if t[i] == ch { return i as isize; }
        i += 1;
    }
    -1
}

/// `t.rfind(ch, lo, hi)` (-1 when absent).
pub fn rfind_ch(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    let mut i = hi;
    while i > lo {
        i -= 1;
        if t[i] == ch { return i as isize; }
    }
    -1
}

/// `pattern.finditer(t, lo, hi)`: matches in `t[..hi]` (so `$` and lookahead see `hi` as the end), searched from `lo`.
pub fn finditer(re: &Regex, t: &[char], lo: usize, hi: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..hi.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], lo, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        pos = e;
        out.push(c);
    }
    out
}

/// Group `n` text (the group must have matched).
pub fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

/// Group `n` span (the group must have matched).
pub fn span(c: &[Option<usize>], n: usize) -> (usize, usize) {
    (c[2 * n].unwrap(), c[2 * n + 1].unwrap())
}

pub fn rstrip(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && py_isspace(t[e - 1]) { e -= 1; }
    &t[..e]
}

pub fn lstrip(t: &[char]) -> &[char] {
    let mut s = 0;
    while s < t.len() && py_isspace(t[s]) { s += 1; }
    &t[s..]
}

pub fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

pub fn find_sub(t: &[char], sub: &[char]) -> Option<usize> {
    if sub.is_empty() { return Some(0); }
    if sub.len() > t.len() { return None; }
    (0..=t.len() - sub.len()).find(|&i| &t[i..i + sub.len()] == sub)
}

/// Concatenate pieces.
pub fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.sub(pattern, '', text)`.
pub fn delete(re: &Regex, t: &[char]) -> Text {
    super::csource::sub(re, t, &[])
}

/// Python's slice end for a possibly negative index into a text of `len`: `t.rfind(x, 0, hi)` treats a negative `hi` from the end.
pub fn norm_end(hi: isize, len: usize) -> usize {
    if hi < 0 { (hi + len as isize).max(0) as usize } else { (hi as usize).min(len) }
}

/// `t.rfind(sub, 0, hi)` with Python's negative-index rule for `hi` (-1 when absent).
pub fn rfind_sub(t: &[char], sub: &[char], hi: isize) -> isize {
    let hi = norm_end(hi, t.len());
    if sub.len() > hi { return -1; }
    let mut i = hi - sub.len();
    loop {
        if &t[i..i + sub.len()] == sub { return i as isize; }
        if i == 0 { return -1; }
        i -= 1;
    }
}

/// `t.rfind(ch, 0, hi)` with Python's negative-index rule for `hi`.
pub fn rfind_ch_neg(t: &[char], ch: char, hi: isize) -> isize {
    rfind_ch(t, ch, 0, norm_end(hi, t.len()))
}

/// `int(text, 0)` of `0[xX][0-9a-fA-F]+ | \d+` as a saturated u128 (a value above 2**127 is only ever compared to small limits).
/// `None`: Python raises (`int('010', 0)`, a non-ASCII digit, which this twin does not read).
pub fn int0(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let mut v: u128 = 0;
        for c in h.chars() {
            let d = c.to_digit(16)?;
            v = v.saturating_mul(16).saturating_add(d as u128);
        }
        return Some(v);
    }
    if !s.chars().all(|c| c.is_ascii_digit()) { return None; }
    if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return None; }
    let mut v: u128 = 0;
    for c in s.chars() {
        v = v.saturating_mul(10).saturating_add(c.to_digit(10).unwrap() as u128);
    }
    Some(v)
}
