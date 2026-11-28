//! constant_term_regroup.py: `(a + K) - b` regrouped as `a - (b - K)` or `(a - b) + K`.
//! Complete for every argument (`str.isdigit` is read as ASCII digits and Unicode decimals only).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, rstrip, slice, slice_from, span};
use super::wave3_m_util::grp;
use super::cs;
use crate::scan::py_isspace;
use crate::unicode::{isalnum, isdecimal};

type Text = Vec<char>;

const FAMILY: &str = "constant_term_regroup";
const LIMIT: usize = 8;

/// `_close(text, at)`: the offset past the bracket that closes the one at `at`.
fn close_(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += match text[i] { '(' | '[' => 1, ')' | ']' => -1, _ => 0 };
        if depth == 0 { return Some(i + 1); }
    }
    None
}

fn arrow(text: &[char], at: usize) -> bool { at >= 2 && text[at - 2] == '-' && text[at - 1] == '>' }

/// `_operand_before(text, end)`.
fn operand_before(text: &[char], end: usize) -> usize {
    let mut at = end;
    while at > 0 && (text[at - 1] == ' ' || text[at - 1] == '\t') { at -= 1; }
    while at > 0 && (text[at - 1] == ')' || text[at - 1] == ']') {
        let mut depth = 0i64;
        while at > 0 {
            at -= 1;
            depth += match text[at] { ')' | ']' => 1, '(' | '[' => -1, _ => 0 };
            if depth == 0 { break; }
        }
    }
    while at > 0 && (isalnum(text[at - 1]) || text[at - 1] == '_' || text[at - 1] == '.' || arrow(text, at)) {
        at -= if arrow(text, at) { 2 } else { 1 };
    }
    at
}

/// `_operand_after(text, at)`.
fn operand_after(text: &[char], mut at: usize) -> Option<(usize, usize)> {
    while at < text.len() && matches!(text[at], ' ' | '\t' | '\n') { at += 1; }
    if text.get(at) == Some(&'(') {
        let end = close_(text, at)?;
        return if re(r"\s*[\w(]").match_at(slice_from(text, end), 0).is_none() { Some((at, end)) } else { None };
    }
    let found = re(&format!(r"{IDENT}(?:\s*(?:->|\.)\s*{IDENT})*")).match_at(text, at)?;
    let mut end = found[1].unwrap();
    while matches!(text.get(end), Some('(') | Some('[')) { end = close_(text, end)?; }
    Some((at, end))
}

fn s(t: &[char]) -> &[char] { super::csource::strip(t) }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(Text, Text)> = vec![];
    let constant = re(r"\+\s*(0[xX][0-9a-fA-F]+|\d+)(?![\w.])");
    let float = re(r"\b(?:f32|f64|float|double)\b|\d\.\d");
    let paren = re(r"\s*\)");
    let minus_re = re(r"\s*-(?![-=>])");
    let mul = re(r"\s*[*/%]");
    let word_end = re(r"[\w\]]\s*$");
    for hit in finditer(&constant, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let first = operand_before(clean, hs);
        let left = s(slice(clean, first, hs));
        let digit = left.first().map_or(false, |&c| c.is_ascii_digit() || (!c.is_ascii() && isdecimal(c)));
        if left.is_empty() || digit || float.search(left, 0).is_some() { continue; }
        let before = rstrip(&clean[..first]);
        let mut rest = he;
        let after = paren.match_at(slice_from(clean, rest), 0);
        let start;
        if after.is_some() && before.last() == Some(&'(') {
            let opening = before.len() - 1;
            if word_end.search(&clean[..opening], 0).is_some() { continue; }
            start = opening;
            rest += after.unwrap()[1].unwrap();
        } else if matches!(before.last(), Some('=') | Some('(') | Some(',')) || before.ends_with(&cs("return")) {
            start = first;
        } else {
            continue;
        }
        let Some(m) = minus_re.match_at(slice_from(clean, rest), 0) else { continue };
        let Some(second) = operand_after(clean, rest + m[1].unwrap()) else { continue };
        if mul.match_at(slice_from(clean, second.1), 0).is_some() { continue; }
        let a = s(slice(source, first, hs));
        let b = slice(source, second.0, second.1);
        let k = grp(clean, &hit, 1).unwrap();
        for variant in 0..2 {
            let mut text: Text = vec![];
            if variant == 0 {
                text.extend_from_slice(a); text.extend(cs(" - (")); text.extend_from_slice(b); text.extend(cs(" - ")); text.extend_from_slice(k); text.push(')');
            } else {
                text.push('('); text.extend_from_slice(a); text.extend(cs(" - ")); text.extend_from_slice(b); text.extend(cs(") + ")); text.extend_from_slice(k);
            }
            if start != first {
                let mut w = cs("("); w.extend_from_slice(&text); w.push(')'); text = w;
            }
            out.push((cs(FAMILY), edit(source, &[(start, second.1, text)])));
        }
        if out.len() >= LIMIT { break; }
    }
    let mut dedup: Vec<(Text, Text)> = vec![];
    for x in out.into_iter().filter(|x| x.1 != source) { if !dedup.contains(&x) { dedup.push(x); } }
    dedup.truncate(LIMIT);
    let _ = py_isspace;
    dedup
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_term_regroup.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
        _ => None,
    }
}
