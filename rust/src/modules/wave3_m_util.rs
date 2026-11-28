//! Small helpers shared by the wave-3 batch M modules (guard_xor_reuse ... pointer_walk_index): `re` calls with `pos`/`endpos`,
//! `int(s, 0)` for the numbers their patterns admit, and the slicing/search spellings the Python modules use.
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

pub type Caps = Vec<Option<usize>>;

pub fn grp<'a>(t: &'a [char], c: &Caps, n: usize) -> Option<&'a [char]> {
    match (c.get(2 * n).copied().flatten(), c.get(2 * n + 1).copied().flatten()) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}
pub fn span(c: &Caps, n: usize) -> (usize, usize) { (c[2 * n].unwrap(), c[2 * n + 1].unwrap()) }

pub fn join(parts: &[&[char]]) -> Vec<char> { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `pattern.finditer(text, pos, endpos)`: the text is cut at `endpos`, the part before `pos` stays visible to lookbehind and `^`.
pub fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Caps> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut p, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, p, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        p = e;
        out.push(c);
    }
    out
}

/// `re.sub(pattern, lambda: repl, text, count)` with a literal replacement (`count` 0: all).
pub fn sub(re: &Regex, repl: &[char], t: &[char], count: usize) -> Vec<char> {
    let mut out = vec![];
    let mut last = 0;
    for (k, m) in re.find_all(t).iter().enumerate() {
        if count > 0 && k == count { break; }
        let (s, e) = span(m, 0);
        out.extend_from_slice(&t[last..s]);
        out.extend_from_slice(repl);
        last = e;
    }
    out.extend_from_slice(&t[last..]);
    out
}

/// A pattern ending in `\Z` inside a group: `re.fullmatch`.
pub fn fullmatch(parts: &[&[char]], flags: u32, t: &[char]) -> Option<Caps> {
    let mut p: Vec<&[char]> = vec![];
    let (open, shut) = (cs("(?:"), cs(r")\Z"));
    p.push(&open);
    p.extend_from_slice(parts);
    p.push(&shut);
    // the group count is unchanged: the wrapper is non-capturing
    rx(&p, flags).match_at(t, 0)
}

/// `int(s, 0)` for `0[xX][0-9a-fA-F]+`, `[0-9]+`. `Err(())`: Python raises (a decimal with a leading zero and a nonzero value);
/// `Ok(None)`: more than 128 bits (callers decide).
pub fn int0(s: &[char]) -> Result<Option<u128>, ()> {
    let st: String = s.iter().collect();
    if let Some(h) = st.strip_prefix("0x").or_else(|| st.strip_prefix("0X")) {
        return Ok(u128::from_str_radix(h, 16).ok());
    }
    if st.len() > 1 && st.starts_with('0') && st.chars().any(|c| c != '0') {
        return Err(());
    }
    Ok(st.parse::<u128>().ok())
}

pub fn find_sub(t: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() { return Some(from); }
    (from..t.len().saturating_sub(needle.len() - 1)).find(|&i| t[i..].starts_with(needle))
}
/// `str.count(sub)`: non-overlapping.
pub fn count_sub(t: &[char], needle: &[char]) -> usize {
    let (mut n, mut i) = (0, 0);
    while let Some(k) = find_sub(t, needle, i) { n += 1; i = k + needle.len(); }
    n
}
/// `str.find(ch, lo, hi)` as an index or -1.
pub fn find_ch(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> {
    (lo..hi.min(t.len())).find(|&i| t[i] == ch)
}
pub fn rfind_ch(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> {
    (lo..hi.min(t.len())).rev().find(|&i| t[i] == ch)
}
pub fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}
pub fn rstrip(t: &[char]) -> &[char] {
    &t[..t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)]
}
pub fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}
