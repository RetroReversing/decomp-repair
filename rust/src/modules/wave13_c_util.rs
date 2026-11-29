//! Small helpers shared by the wave-13 batch C modules: `Err(())` is "Python raises here" (the caller answers `ni`),
//! the spellings of `int(s, 0)`, hex formatting, `re.fullmatch` and group text.
use super::pattern_repairs::re;
use super::wave3_m_util::{fullmatch, int0};
use super::cs;

pub type R<T> = Result<T, ()>;
pub type Text = Vec<char>;
pub type Caps = Vec<Option<usize>>;

pub fn txt(t: &[char]) -> String { t.iter().collect() }
/// The text of group `k` (must have taken part).
pub fn g<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> &'a [char] { &t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()] }
/// Group `k` when it took part.
pub fn go<'a>(t: &'a [char], c: &[Option<usize>], k: usize) -> Option<&'a [char]> {
    match (c.get(2 * k).copied().flatten(), c.get(2 * k + 1).copied().flatten()) { (Some(a), Some(b)) => Some(&t[a..b]), _ => None }
}
/// `re.fullmatch(pattern, t)`.
pub fn full(pat: &str, t: &[char]) -> Option<Caps> { fullmatch(&[&cs(pat)], 0, t) }
/// `int(s, 0)` for text a `NUMBER`-like pattern matched; `Err` when Python raises (or the value does not fit 100 bits).
pub fn num(s: &[char]) -> R<i128> {
    match int0(s)? { Some(v) if v < (1u128 << 100) => Ok(v as i128), _ => Err(()) }
}
pub fn rem(p: &str) -> crate::pyre::Regex { re(p) }
/// `s.startswith(p)` on a char slice.
pub fn starts(t: &[char], p: &str) -> bool { t.iter().copied().eq(p.chars().take(t.len())) && t.len() >= p.chars().count() }
/// Index of the first occurrence of `needle` at or after `from`.
pub fn find_at(t: &[char], needle: &str, from: usize) -> Option<usize> {
    let n = cs(needle);
    if n.is_empty() { return Some(from); }
    (from..t.len().saturating_sub(n.len() - 1)).find(|&i| t[i..].starts_with(&n))
}
pub fn has(t: &[char], needle: &str) -> bool { find_at(t, needle, 0).is_some() }
/// `int(s, 16)` for hex digits only; `Err` past 100 bits.
pub fn hex_int(s: &[char]) -> R<i128> {
    match u128::from_str_radix(&txt(s), 16) { Ok(v) if v < (1u128 << 100) => Ok(v as i128), _ => Err(()) }
}
/// `int(s)` for ASCII decimal digits only; `Err` past 100 bits.
pub fn dec_int(s: &[char]) -> R<i128> {
    match txt(s).parse::<u128>() { Ok(v) if v < (1u128 << 100) => Ok(v as i128), _ => Err(()) }
}
/// `' '.join(s.split())`.
pub fn squash(s: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in s.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}
/// `integer_repair_support.integer(text)`: `Err` when Python raises (or the value is huge).
pub fn intg(t: &[char]) -> R<i128> { super::integer_repair_support::integer(t).ok_or(()) }
/// `re.fullmatch(pattern, t)` with `flags`; also the pattern's group names (the wrapper group does not renumber).
pub fn full_named(pat: &str, flags: u32, t: &[char]) -> Option<(Caps, std::collections::HashMap<String, usize>)> {
    let names = super::rx(&[&cs(pat)], flags).names.clone();
    fullmatch(&[&cs(pat)], flags, t).map(|c| (c, names))
}
