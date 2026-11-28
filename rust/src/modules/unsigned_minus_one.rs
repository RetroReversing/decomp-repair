//! unsigned_minus_one.py: a halfword given -1 that the target builds as `ori $r,$zero,0xFFFF`: the field is unsigned.
use super::cs;
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, slice};
use std::collections::BTreeSet;

const FAMILY: &str = "unsigned_minus_one";
const LIMIT: usize = 4;

/// `variants(source, name, asm='', arch='mips')`.
pub fn variants(source: &[char], name: &[char], asm: &[char], arch: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if arch != cs("mips").as_slice() || re(r"\bori\s+\$\w+\s*,\s*\$zero\s*,\s*\(?\s*0[xX][fF]{4}\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, span.0, span.1);
    let mut names: Vec<Vec<char>> = vec![];
    for m in finditer(&re(&format!(r"(?:\.|->|[;{{}}]\s*)({IDENT})\s*=\s*-\s*1\s*;")), region, 0, region.len()) {
        let n = group(region, &m, 1).to_vec();
        if !names.contains(&n) {
            names.push(n);
        }
    }
    let mut places: Vec<(Vec<char>, BTreeSet<(usize, usize)>)> = vec![];
    for member in &names {
        let pattern = re(&format!(r"\b(s16)\s+(?:{IDENT}\s*,\s*)*{}\s*(?=[;\[,])", member.iter().collect::<String>()));
        for hit in finditer(&pattern, &clean, 0, clean.len()) {
            let sp = (hit[2].unwrap(), hit[3].unwrap());
            match places.iter_mut().find(|(k, _)| k == member) {
                Some((_, set)) => {
                    set.insert(sp);
                }
                None => places.push((member.clone(), BTreeSet::from([sp]))),
            }
        }
    }
    let apply = |spans: &BTreeSet<(usize, usize)>| -> Vec<char> {
        let mut text = source.to_vec();
        for &(a, b) in spans.iter().rev() {
            let mut t = text[..a.min(text.len())].to_vec();
            t.extend(cs("u16"));
            t.extend_from_slice(&text[b.min(text.len())..]);
            text = t;
        }
        text
    };
    let mut result: Vec<Vec<char>> = vec![];
    if !places.is_empty() {
        let all: BTreeSet<(usize, usize)> = places.iter().flat_map(|(_, s)| s.iter().copied()).collect();
        result.push(apply(&all));
    }
    for (_, spans) in &places {
        result.push(apply(spans));
    }
    let mut unique: Vec<Vec<char>> = vec![];
    for r in result {
        if !unique.contains(&r) {
            unique.push(r);
        }
    }
    unique.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_minus_one.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
