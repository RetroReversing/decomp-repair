//! zero_index_member.py: a global inside a record array's first element, read through the zero index the game used.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

const FAMILY: &str = "zero_index_member";
const LIMIT: i64 = 0x200;
const SCALAR: &str = r"(?:[su](?:8|16|32)|f32|(?:(?:unsigned|signed)\s+)?(?:char|short|int|long))";

fn cat(parts: &[&[char]]) -> Vec<char> { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// Every write of `local` in the body is a plain `= 0;`, and there is one.
fn zero_only(body: &[char], local: &[char]) -> bool {
    let n = escape(local);
    let bad = rx(&[&cs(r"(?:\+\+|--|(?<!&)&(?!&))\s*\b"), &n, &cs(r"\b|\b"), &n, &cs(r"\b\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)=)")], 0);
    if bad.search(body, 0).is_some() {
        return false;
    }
    let w = rx(&[&cs(r"\b"), &n, &cs(r"\b\s*=(?!=)\s*([^;,)]*)")], 0);
    let writes = w.find_all(body);
    !writes.is_empty() && writes.iter().all(|m| strip(&body[m[2].unwrap()..m[3].unwrap()]) == &cs("0")[..])
}

fn hex(v: i64) -> Vec<char> { cs(&format!("{:#x}", v)) }

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(start) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let body = &clean[start..span.1];
    let mut arrays: Vec<(i64, (Vec<char>, Vec<char>))> = vec![];
    let indexed = rx(&[&cs(r"\b(D_([0-9A-F]{8}))\s*\[\s*([A-Za-z_]\w*)\s*\]")], 0);
    for m in indexed.find_all(body) {
        let local = &body[m[6].unwrap()..m[7].unwrap()];
        if zero_only(body, local) {
            let addr: String = body[m[4].unwrap()..m[5].unwrap()].iter().collect();
            let addr = i64::from_str_radix(&addr, 16).unwrap();
            if !arrays.iter().any(|(k, _)| *k == addr) {
                arrays.push((addr, (body[m[2].unwrap()..m[3].unwrap()].to_vec(), local.to_vec())));
            }
        }
    }
    if arrays.is_empty() {
        return vec![];
    }
    let declarations = cat(&[&clean[..span.0], &['\n'], &blank(header)]);
    let sym_rx = rx(&[&cs(r"\bD_[0-9A-F]{8}\b")], 0);
    let symbols: BTreeSet<Vec<char>> = sym_rx.find_all(body).iter().map(|m| body[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut edits: Vec<Vec<(usize, usize, Vec<char>)>> = vec![];
    for symbol in &symbols {
        let esc = escape(symbol);
        let declared = rx(&[&cs(r"\bextern\s+(?:volatile\s+)?("), &cs(SCALAR), &cs(r")\s+"), &esc, &cs(r"\s*;")], 0);
        let Some(d) = declared.search(&declarations, 0) else { continue };
        let ty = &declarations[d[2].unwrap()..d[3].unwrap()];
        let addr: String = symbol[2..].iter().collect();
        let address = i64::from_str_radix(&addr, 16).unwrap();
        let Some(base) = arrays.iter().map(|(b, _)| *b).filter(|b| address - b > 0 && address - b < LIMIT).max() else { continue };
        let (array, local) = &arrays.iter().find(|(b, _)| *b == base).unwrap().1;
        let text = cat(&[&cs("(*("), ty, &cs(" *) ((char *) &"), array, &cs("["), local, &cs("] + "), &hex(address - base), &cs("))")]);
        let use_rx = rx(&[&cs(r"(?<![&.>\w])"), &esc, &cs(r"\b(?!\s*[\[.])")], 0);
        let spans: Vec<(usize, usize, Vec<char>)> = use_rx.find_all(body).iter().map(|m| (start + m[0].unwrap(), start + m[1].unwrap(), text.clone())).collect();
        if !spans.is_empty() {
            edits.push(spans);
        }
    }
    let apply = |chosen: Vec<(usize, usize, Vec<char>)>| -> Vec<char> {
        let mut chosen = chosen;
        chosen.sort_by(|a, b| b.cmp(a));
        let mut out = source.to_vec();
        for (lo, hi, t) in chosen {
            out = cat(&[&out[..lo], &t, &out[hi..]]);
        }
        out
    };
    let mut found: Vec<(String, Vec<char>)> = edits.iter().map(|e| (FAMILY.to_string(), apply(e.clone()))).collect();
    if edits.len() > 1 {
        found.insert(0, (FAMILY.to_string(), apply(edits.iter().flatten().cloned().collect())));
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_index_member.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
