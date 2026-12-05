//! halfword_sign_repairs.py: m2c's `((E != 0) * -0x10000) | 0x10000` with the sign held in an `s16` first.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{close, group, re, slice, slice_from};
use crate::pyre::Regex;

const FAMILY: &str = "halfword_sign";
const NAME: &str = "__repair_sign";

fn product() -> Regex {
    re(r"\(\s*\(\s*(?P<test>\((?:[^()]|\([^()]*\))*\)|[A-Za-z_]\w*)\s*!=\s*0\s*\)\s*\*\s*-0x(?P<k>[0-9A-Fa-f]*)0000\s*\)\s*\|\s*0x(?P=k)0000")
}

/// `text.find(ch, lo, hi)`.
pub fn find_in(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> {
    (lo..hi.min(t.len())).find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = find_in(&clean, '{', span.0, span.1);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    if super::pattern_repairs::contains(&clean, NAME) {
        return vec![];
    }
    let Some(hit) = product().search(&clean[..end.min(clean.len())], opening) else { return vec![] };
    if group(&clean, &hit, 2) != ['1'] {
        return vec![];
    }
    let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
    let line = clean[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent: Vec<char> = clean[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let test = slice(source, hit[2].unwrap(), hit[3].unwrap());
    let mut text: Vec<char> = source[..line].to_vec();
    text.extend(&indent);
    text.extend(cs(&format!("{NAME} = -(")));
    text.extend_from_slice(test);
    text.extend(cs(" != 0);\n"));
    text.extend_from_slice(&source[line..hs]);
    text.extend(cs(&format!("({NAME} << 16) | 0x10000")));
    text.extend_from_slice(slice_from(source, he));
    let mut out = text[..opening + 1].to_vec();
    out.extend(cs(&format!("\n    s16 {NAME};")));
    out.extend_from_slice(&text[opening + 1..]);
    vec![(cs(FAMILY), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_sign_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
