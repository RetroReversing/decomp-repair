//! sibling_return_store.py: a literal field store one pointer of a record type gets, written for another one that is returned.
use super::integer_repair_support::{view, IDENT, NUMBER};
use super::wave3_m_util::{finditer, grp, lstrip, rfind_ch, rstrip, strip};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "sibling_return_store";
const LIMIT: usize = 32;
type Text = Vec<char>;

fn split_join(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut word = false;
    for &c in t {
        if py_isspace(c) { word = false; } else {
            if !word && !out.is_empty() { out.push(' '); }
            word = true;
            out.push(c);
        }
    }
    out
}

/// `_pointers(text)`: each single-level pointer declared in `text` and the type it points to (a name given two types is dropped).
pub fn pointers(text: &[char]) -> Vec<(Text, Text)> {
    let declaration = rx(&[&cs(&format!(
        r"(?:(?<=[;{{}}(,])|^)\s*(?:(?:const|volatile|register|static)\s+)*(?P<type>(?:struct\s+|union\s+)?{IDENT})\b(?P<rest>\s*\*\s*{IDENT}(?:\s*=\s*[^,;(){{}}]+)?(?:\s*,\s*\*\s*{IDENT}(?:\s*=\s*[^,;(){{}}]+)?)*)\s*(?=[;,)])"))], 0);
    let pointer = rx(&[&cs(&format!(r"(?:^|,)\s*\*\s*({IDENT})"))], 0);
    let mut found: Vec<(Text, Option<Text>)> = vec![];
    for hit in declaration.find_all(text) {
        let kind = split_join(grp(text, &hit, 1).unwrap());
        if ["return", "else", "sizeof", "goto", "case"].contains(&kind.iter().collect::<String>().as_str()) { continue; }
        let rest = grp(text, &hit, 2).unwrap();
        for p in pointer.find_all(rest) {
            let name = grp(rest, &p, 1).unwrap().to_vec();
            match found.iter_mut().find(|(n, _)| *n == name) {
                Some(e) => { if e.1.as_ref() != Some(&kind) { e.1 = None; } }
                None => found.push((name, Some(kind.clone()))),
            }
        }
    }
    found.into_iter().filter_map(|(n, k)| k.filter(|k| *k != cs("void")).map(|k| (n, k))).collect()
}

/// `_block_start(clean, floor, at)`: the offset of the brace that opens the innermost block holding `at`.
pub fn block_start(clean: &[char], floor: usize, at: usize) -> usize {
    let mut depth = 0;
    let mut i = at;
    while i > floor {
        i -= 1;
        if clean[i] == '}' { depth += 1; } else if clean[i] == '{' {
            if depth == 0 { return i; }
            depth -= 1;
        }
    }
    floor
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let head = rfind_ch_str(clean, name, part.opening);
    let from = (head + name.len() as isize).max(0) as usize;
    let ptrs = pointers(&clean[from.min(part.end)..part.end]);
    let get = |n: &[char]| ptrs.iter().find(|(p, _)| p == n).map(|(_, k)| k.clone());
    let store_re = rx(&[&cs(&format!(
        r"(?<![\w.>])(?P<base>{IDENT})\s*->\s*(?P<field>{IDENT}(?:\.{IDENT})*)\s*=\s*(?P<value>-?\s*{NUMBER}|NULL)\s*;"))], 0);
    let mut stores: Vec<(Text, Text, Text, Text)> = vec![];
    for s in finditer(&store_re, clean, part.opening, part.end) {
        let base = grp(clean, &s, 1).unwrap();
        if let Some(k) = get(base) {
            let (a, b) = (s[6].unwrap(), s[7].unwrap());
            stores.push((k, base.to_vec(), grp(clean, &s, 2).unwrap().to_vec(), source[a..b].to_vec()));
        }
    }
    let ret_re = rx(&[&cs(&format!(r"\breturn\s+(?P<name>{IDENT})\s*;"))], 0);
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for back in finditer(&ret_re, clean, part.opening, part.end) {
        let target = grp(clean, &back, 1).unwrap();
        let Some(kind) = get(target) else { continue };
        let (bs, be) = (back[0].unwrap(), back[1].unwrap());
        let here = &clean[block_start(clean, part.opening, bs)..bs];
        for (stored, base, field, value) in &stores {
            if *stored != kind || base == target { continue; }
            let pat = rx(&[&cs(r"\b"), target, &cs(r"\s*->\s*"), &escape(field), &cs(r"\s*=(?!=)")], 0);
            if pat.search(here, 0).is_some() { continue; }
            let mut statement: Text = target.to_vec();
            statement.extend(cs("->"));
            statement.extend_from_slice(field);
            statement.extend(cs(" = "));
            statement.extend_from_slice(value);
            statement.push(';');
            let before = rstrip(&clean[part.opening..bs]);
            let last = *before.last().unwrap();
            let mut child: Text = source[..bs].to_vec();
            if "{};:".contains(last) {
                let ls = rfind_ch(source, '\n', 0, bs).map_or(0, |x| x + 1);
                let indent = &source[ls..bs];
                let gap: Text = if strip(indent).is_empty() { let mut g = vec!['\n']; g.extend_from_slice(indent); g } else { vec![' '] };
                child.extend(statement);
                child.extend(gap);
                child.extend_from_slice(&source[bs..]);
            } else {
                child.extend(cs("{ "));
                child.extend(statement);
                child.push(' ');
                child.extend_from_slice(&source[bs..be]);
                child.extend(cs(" }"));
                child.extend_from_slice(&source[be..]);
            }
            if !seen.contains(&child) {
                seen.push(child.clone());
                result.push((cs(FAMILY), child));
            }
            if result.len() >= LIMIT { return result; }
        }
    }
    let _ = lstrip;
    result
}

/// `str.rfind(sub, 0, end)` as an index or -1.
fn rfind_ch_str(t: &[char], sub: &[char], end: usize) -> isize {
    let end = end.min(t.len());
    if sub.len() > end { return -1; }
    (0..=end - sub.len()).rev().find(|&i| t[i..i + sub.len()] == *sub).map_or(-1, |x| x as isize)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_return_store.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
