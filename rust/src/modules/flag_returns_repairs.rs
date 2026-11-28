//! flag_returns_repairs.py: a result variable that only ever holds constants, returned where each is set.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span, splice};
use super::cs;

const FAMILY: &str = "flag_returns";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, span_.0, span_.1);
    let Some(rel) = region.iter().position(|&c| c == '{') else { return vec![] };
    let opening = span_.0 + rel;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let whole = slice(&clean, opening, end);
    let Some(tail) = re(&format!(r"\breturn\s+({IDENT})\s*;\s*\}}\s*$")).search(whole, 0) else { return vec![] };
    let var: String = group(whole, &tail, 1).iter().collect();
    let returned_at = opening + span(&tail, 0).0;
    let body = whole;
    let uses = finditer(&re(&format!(r"(?<![\w.>]){var}\b")), body, 0, body.len());
    let assigns = finditer(&re_m(&format!(r"^([ \t]*)(?:register\s+)?{var}\s*=\s*({NUMBER})\s*;[ \t]*\n")), body, 0, body.len());
    let declared = re_m(&format!(r"^[ \t]*(?:register\s+)?[\w ]+?\s+{var}\s*;[ \t]*\n")).search(body, 0);
    let Some(declared) = declared else { return vec![] };
    if assigns.is_empty() || uses.len() != assigns.len() + 2 {
        return vec![];
    }
    let first = &assigns[0];
    let (d0, d1) = span(&declared, 0);
    let (f0, f1) = span(first, 0);
    let mut edits = vec![(opening + d0, opening + d1, vec![]), (opening + f0, opening + f1, vec![])];
    let default = group(body, first, 2).to_vec();
    let register = re_m(r"^[ \t]*register\s");
    let leftover = re(r"[^\s}]");
    for m in &assigns[1..] {
        let (a, b) = span(m, 0);
        let value = group(body, m, 2);
        if register.search(slice(&clean, opening + a, opening + b), 0).is_some() {
            if value != default.as_slice() {
                return vec![];
            }
            edits.push((opening + a, opening + b, vec![]));
            continue;
        }
        let after = slice(&clean, opening + b, returned_at);
        if leftover.search(after, 0).is_some() {
            return vec![];
        }
        let mut new = group(body, m, 1).to_vec();
        new.extend_from_slice(&cs("return "));
        new.extend_from_slice(value);
        new.extend_from_slice(&cs(";\n"));
        edits.push((opening + a, opening + b, new));
    }
    let semicolon = clean[returned_at..].iter().position(|&c| c == ';').map(|p| returned_at + p + 1).unwrap_or(0);
    let mut last = cs("return ");
    last.extend_from_slice(&default);
    last.push(';');
    edits.push((returned_at, semicolon, last));
    edits.sort();
    edits.reverse();
    let text = splice(source.to_vec(), &edits);
    if text != source { vec![(cs(FAMILY), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_returns_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
