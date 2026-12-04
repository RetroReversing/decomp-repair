//! narrow_sum_unsigned_constant.py: a sum stored into a halfword, whose 16-bit constant is written unsigned.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

const FAMILY: &str = "narrow_sum_unsigned_constant";
const STORE: &str = r"(?:(?<=[;{}])|(?m:^))(?:[ \t\n]*do\s*\{)?[ \t]*(?:\(\s*)?\*\s*\(?\s*\(?\s*(?:u16|s16|unsigned\s+short|short)\s*\*\s*\)[^=;]*?=(?!=)\s*([^;]*);";

/// `pattern.finditer(text, pos, endpos)`: the text is cut at `endpos`, the lookbehind still sees what precedes `pos`.
fn finditer(re: &Regex, t: &[char], pos: usize, end: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..end.min(t.len())];
    let (mut out, mut p, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, p, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        p = e;
        out.push(c);
    }
    out
}

/// The right-hand sides (start, end of group `right`) of every halfword store in the function span, in Python's order.
fn stores(clean: &[char], span: (usize, usize)) -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = finditer(&rx(&[&cs(STORE)], 0), clean, span.0, span.1)
        .iter().map(|m| (m[2].unwrap(), m[3].unwrap())).collect();
    let decl = rx(&[&cs(r"(?m)^[ \t]*extern\s+(?:u16|s16|unsigned\s+short|short)\s+([A-Za-z_]\w*)\s*(?:\[[^\]]*\])*\s*;")], 0);
    let mut names: BTreeSet<Vec<char>> = BTreeSet::new();
    let head = &clean[..span.0];
    for m in decl.find_all(head) {
        names.insert(head[m[2].unwrap()..m[3].unwrap()].to_vec());
    }
    if !names.is_empty() {
        let mut p = cs(r"(?:(?<=[;{}])|(?m:^))(?:[ \t\n]*do\s*\{)?[ \t\n]*(?:");
        for (i, n) in names.iter().enumerate() {
            if i > 0 { p.push('|'); }
            p.extend(escape(n));
        }
        p.extend(cs(r")\s*(?:\[[^\];]*\])*\s*=(?!=)\s*([^;]*);"));
        let re = Regex::new(&p, 0).unwrap();
        out.extend(finditer(&re, clean, span.0, span.1).iter().map(|m| (m[2].unwrap(), m[3].unwrap())));
    }
    out
}

/// `variants(source, name)`: one child with every unsuffixed 0x8000..0xFFFF constant in a halfword store suffixed `U`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let constant = rx(&[&cs(r"(?<![\w.])(0[xX][0-9a-fA-F]{4})(?![\w])")], 0);
    let mut edits: BTreeSet<usize> = BTreeSet::new();
    for (rs, re_) in stores(&clean, span) {
        for m in finditer(&constant, &clean, rs, re_) {
            let (cs_, ce) = (m[2].unwrap(), m[3].unwrap());
            let text: String = clean[cs_ + 2..ce].iter().collect();
            let value = i64::from_str_radix(&text, 16).unwrap();
            // `'' not in 'uUlL'` is False in Python: a constant at the very end of the text is skipped
            let next_ok = ce < clean.len() && !"uUlL".contains(clean[ce]);
            if (0x8000..=0xFFFF).contains(&value) && next_ok {
                edits.insert(ce);
            }
        }
    }
    if edits.is_empty() {
        return vec![];
    }
    let mut out = source.to_vec();
    for &at in edits.iter().rev() {
        out.insert(at, 'U');
    }
    vec![(FAMILY.to_string(), out)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_sum_unsigned_constant.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
