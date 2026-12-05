//! scaled_store_address_local.py: a byte store at `base[K + (index * S)]` written as a pointer local holding `base + index * S`.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "scaled_store_address_local";
const FAMILY_ALL: &str = "scaled_store_address_local_all";
const LIMIT: usize = 12;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|\d+";
type S = Vec<char>;

fn cat(parts: &[&[char]]) -> S {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_sum(text)`: `(K, index, S)` of `K + (index * S)` or `(index * S) + K` (a whole-text match), or `None`.
fn sum(t: &[char]) -> Option<(S, S, S)> {
    let scaled = format!(r"\(?\s*({IDENT})\s*\*\s*({NUMBER})\s*\)?");
    let first = rx(&[&cs(&format!(r"(?:\s*({NUMBER})\s*\+\s*{scaled}\s*)\Z"))], 0);
    let g = |m: &Vec<Option<usize>>, n: usize| t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
    if let Some(m) = first.match_at(t, 0) {
        return Some((g(&m, 1), g(&m, 2), g(&m, 3)));
    }
    let second = rx(&[&cs(&format!(r"(?:\s*{scaled}\s*\+\s*({NUMBER})\s*)\Z"))], 0);
    if let Some(m) = second.match_at(t, 0) {
        return Some((g(&m, 3), g(&m, 1), g(&m, 2)));
    }
    None
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> S {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return vec![] };
    let end_c = end.min(clean.len());
    let region = &clean[start.min(end_c)..end_c];
    if rx(&[&cs(r"\b(?:volatile|asm|__asm__)\b")], 0).search(region, 0).is_some() {
        return vec![];
    }
    let Some(opening) = (start..end_c).find(|&i| clean[i] == '{') else { return vec![] };
    let byte = r"(?:u8|s8|char|unsigned\s+char|signed\s+char)";
    let bases: BTreeSet<S> = rx(&[&cs(&format!(r"\b{byte}\s*\*\s*({IDENT})\b"))], 0)
        .find_all(region)
        .iter()
        .map(|m| region[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let taken: BTreeSet<S> = rx(&[&cs(IDENT)], 0).find_all(&clean).iter().map(|m| clean[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    // (start, end, base, k, index, scale, value)
    let mut hits: Vec<(usize, usize, S, S, S, S, S)> = vec![];
    let view = &clean[..end_c];
    for base in &bases {
        let pattern = rx(&[&cs(r"(?<![\w.>])("), base, &cs(r")\s*\[(?P<sum>[^\[\];]*)\]\s*=(?!=)\s*(?P<value>[^;{}]*);")], 0);
        let (mut pos, mut adv) = (opening, false);
        while let Some(m) = pattern.search_from(view, pos, adv) {
            let (hs, he) = (m[0].unwrap(), m[1].unwrap());
            adv = hs == he;
            pos = he;
            let sum_t = &view[m[4].unwrap()..m[5].unwrap()];
            let Some((k, index, scale)) = sum(sum_t) else { continue };
            let before = &clean[opening..hs];
            let n = before.iter().rposition(|&c| !py_isspace(c)).map_or(0, |i| i + 1);
            if !matches!(before[..n].last(), Some('{' | ';' | '}')) {
                continue;
            }
            let statement = replace_all(&view[hs..he], sum_t, &[]);
            let effect = rx(&[&cs(r"\+\+|--|\w\s*\(|\b(?:"), &escape(&index), &cs("|"), base, &cs(r")\s*[-+*/&|^]?=(?!=)")], 0);
            if effect.search(&statement, 0).is_some() {
                continue;
            }
            let value = strip(&view[m[6].unwrap()..m[7].unwrap()]).to_vec();
            hits.push((hs, he, base.clone(), k, index, scale, value));
        }
    }
    if hits.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&(usize, usize, S, S, S, S, S)]| -> S {
        let mut names: Vec<S> = vec![];
        let mut number = 0;
        while names.len() < chosen.len() {
            number += 1;
            let c = cs(&format!("addr{number}"));
            if !taken.contains(&c) {
                names.push(c);
            }
        }
        let mut pairs: Vec<(&(usize, usize, S, S, S, S, S), &S)> = chosen.iter().copied().zip(names.iter()).collect();
        pairs.sort_by(|a, b| b.0.cmp(a.0));
        let mut text = source.to_vec();
        for ((begin, stop, base, k, index, scale, value), local) in pairs {
            let new = cat(&[local, &cs(" = "), base, &cs(" + ("), index, &cs(" * "), scale, &cs("); "), local, &cs("["), k, &cs("] = "), value, &cs(";")]);
            text = cat(&[&text[..*begin], &new, &text[*stop..]]);
        }
        let mut declared = vec![];
        for local in &names {
            declared.extend(cs("\n    u8 *"));
            declared.extend_from_slice(local);
            declared.push(';');
        }
        let brace = (start..text.len()).find(|&i| text[i] == '{').unwrap();
        cat(&[&text[..brace + 1], &declared, &text[brace + 1..]])
    };
    let mut result = vec![];
    for h in hits.iter().take(LIMIT) {
        result.push((cs(FAMILY), build(&[h])));
    }
    if hits.len() > 1 {
        result.push((cs(FAMILY_ALL), build(&hits.iter().take(LIMIT).collect::<Vec<_>>())));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_store_address_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
