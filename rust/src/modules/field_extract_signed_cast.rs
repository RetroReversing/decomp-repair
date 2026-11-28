//! field_extract_signed_cast.py: `((word >> n) & mask)` compared with a counter, read as the signed int a bit-field is.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};

const FAMILY: &str = "field_extract_signed_cast";
const LIMIT: usize = 4;

fn beside_relation(clean: &[char], start: usize, end: usize) -> bool {
    let before = rstrip(&clean[..start]);
    let after = lstrip(&clean[end..]);
    if before.ends_with(&cs("<<")) || before.ends_with(&cs(">>")) || after.starts_with(&cs("<<")) || after.starts_with(&cs(">>")) {
        return false;
    }
    let last2 = &before[before.len().saturating_sub(2)..];
    last2.iter().any(|&c| c == '<' || c == '>') || after.first().is_some_and(|&c| c == '<' || c == '>')
}

/// `variants(source, name)`. `None`: Python raises (`int('010', 0)` on a mask like `010`).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let extract = rx(&[&cs(r"\(\s*\(\s*([^()]*(?:\([^()]*\)[^()]*)*)>>\s*(0x[0-9a-fA-F]+|\d+)\s*\)\s*&\s*(0x[0-9a-fA-F]+|\d+)\s*\)")], 0);
    let cast = rx(&[&cs(r"\(\s*s32\s*\)\s*$")], 0);
    let bad = rx(&[&cs(r"\+\+|--|[^=!<>]=[^=]|\b[a-z_]\w*\s*\(")], 0);
    let mut sites: Vec<(usize, usize)> = vec![];
    for hit in finditer(&extract, &clean, sp.0, sp.1) {
        let (start, end) = span(&hit, 0);
        let m = int0(grp(&clean, &hit, 3).unwrap()).ok()?;
        if m.map_or(true, |m| m > 0xFFFF) || cast.search(&clean[..start], 0).is_some() { continue; }
        let x = grp(&clean, &hit, 1).unwrap();
        if bad.search(x, 0).is_some() || !beside_relation(&clean, start, end) { continue; }
        sites.push((start, end));
    }
    let mut out: Vec<Vec<char>> = sites.iter().map(|&(a, b)| join(&[&source[..a], &cs("(s32) "), &source[a..b], &source[b..]])).collect();
    if sites.len() > 1 {
        let mut text = source.to_vec();
        for &(a, b) in sites.iter().rev() {
            text = join(&[&text[..a], &cs("(s32) "), &text[a..b], &text[b..]]);
        }
        out.push(text);
    }
    let mut seen: Vec<Vec<char>> = vec![];
    for t in out { if !seen.contains(&t) { seen.push(t); } }
    Some(seen.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_extract_signed_cast.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
