//! or_constant_lead.py: a packed word's constant written first in its `|` chain.
//! Complete for every argument (no keep-Python domain).
use super::csource::find;
use super::pattern_repairs::{close_paren, re, slice, splice, Edit};
use super::wave3_m_util::{fullmatch, grp, span, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "or_constant_lead";
const MAX_CHILDREN: usize = 6;

/// `_split_or(text)`: the terms of a top-level `|` chain (not `||`), `None` without one.
fn split_or(text: &[char]) -> Option<Vec<Text>> {
    let (mut terms, mut depth, mut start): (Vec<Text>, i64, usize) = (vec![], 0, 0);
    for (pos, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '|' && depth == 0 && (pos == 0 || text[pos - 1] != '|') && text.get(pos + 1) != Some(&'|') {
            terms.push(strip(&text[start..pos]).to_vec());
            start = pos + 1;
        }
    }
    if terms.is_empty() {
        return None;
    }
    terms.push(strip(&text[start..]).to_vec());
    Some(terms)
}

/// `_flatten(text)`: the terms of an or-chain, a parenthesised group that is itself an or-chain flattened into it.
fn flatten(text: &[char]) -> Vec<Text> {
    match split_or(text) {
        None => {
            let stripped = strip(text);
            if stripped.first() == Some(&'(') && close_paren(stripped, 0) == Some(stripped.len()) {
                if let Some(inner) = split_or(&stripped[1..stripped.len() - 1]) {
                    return inner.iter().flat_map(|t| flatten(t)).collect();
                }
            }
            vec![stripped.to_vec()]
        }
        Some(terms) => terms.iter().flat_map(|t| flatten(t)).collect(),
    }
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    sorted.reverse();
    splice(source.to_vec(), &sorted)
}

fn nows(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let text = slice(source, sp.0, sp.1);
    let assign = re(r"(?P<lhs>[A-Za-z_][\w.\->\[\]*]*)(?P<op>\s*=(?!=)\s*)(?P<rhs>[^;{}=]+);");
    let constant = cs(r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*");
    let primary = cs(r"[\w.\->\[\]]+|\(.*\)");
    let bad = re(r"[?:]|\|\||&&");
    let mut edits: Vec<Edit> = vec![];
    for hit in assign.find_all(text) {
        let rhs = grp(text, &hit, 3).unwrap();
        if bad.search(rhs, 0).is_some() || !rhs.contains(&'|') {
            continue;
        }
        let mut terms = flatten(rhs);
        let constants: Vec<usize> = (0..terms.len()).filter(|&i| fullmatch(&[&constant], 0, &terms[i]).is_some()).collect();
        if terms.len() < 2 || constants.len() != 1 || constants[0] == 0 {
            continue;
        }
        let lead = terms.remove(constants[0]);
        let mut parts: Vec<Text> = vec![lead];
        for t in &terms {
            let simple = fullmatch(&[&primary], 0, t).is_some() && (t.first() != Some(&'(') || close_paren(t, 0) == Some(t.len()));
            if simple {
                parts.push(t.clone());
            } else {
                let mut w = vec!['('];
                w.extend_from_slice(t);
                w.push(')');
                parts.push(w);
            }
        }
        let new: Text = parts.join(&cs(" | ")[..]);
        let nospace = |t: &[char]| -> Text { t.iter().copied().filter(|&c| c != ' ').collect() };
        if nospace(&new) == nospace(rhs) {
            continue;
        }
        let (rs, re_) = span(&hit, 3);
        edits.push((sp.0 + rs, sp.0 + re_, new));
    }
    let mut groups: Vec<(Text, Vec<Edit>)> = vec![];
    for ed in &edits {
        let key = nows(&ed.2);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(ed.clone()),
            None => groups.push((key, vec![ed.clone()])),
        }
    }
    let mut out: Vec<(String, Text)> = groups.iter().take(MAX_CHILDREN - 1).map(|(_, g)| (FAMILY.to_string(), apply(source, g))).collect();
    if groups.len() > 1 {
        out.push((FAMILY.to_string(), apply(source, &edits)));
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_constant_lead.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
