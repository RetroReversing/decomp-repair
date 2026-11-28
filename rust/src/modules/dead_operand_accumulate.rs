//! dead_operand_accumulate.py: a sum's operand that is never read again, advanced in place first.
use super::cs;
use super::integer_repair_support::{decl_regex, edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, slice, slice_from};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "dead_operand_accumulate";
const LIMIT: usize = 4;

/// `text.rfind(mark, lo, hi)`, -1 when absent.
fn rfind_in(t: &[char], mark: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    (lo..hi).rev().find(|&i| t[i] == mark).map_or(-1, |i| i as isize)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = part.body();
    if re(r"\b(?:for|while|do|goto|volatile|asm|__asm__)\b").search(body, 0).is_some() {
        return vec![];
    }
    let locals: BTreeSet<Vec<char>> =
        finditer(&decl_regex(), clean, part.opening, part.end).iter().map(|m| group(clean, m, 2).to_vec()).collect();
    let sum = re(&format!(r"\(\s*({IDENT})\s*\+\s*({IDENT}|{NUMBER})\s*(?=[+)])"));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&sum, clean, part.opening, part.end) {
        let (left, right) = (group(clean, &hit, 1), group(clean, &hit, 2));
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !locals.contains(left) || left == right || re(r"[\w\]]\s*$").search(&clean[..hs], 0).is_some() {
            continue;
        }
        let before = [';', '{', '}'].iter().map(|&m| rfind_in(clean, m, part.opening, hs)).max().unwrap();
        let end = clean[he..].iter().position(|&c| c == ';').map(|p| p + he);
        let Some(end) = end else { continue };
        if before < 0 {
            continue;
        }
        let before = before as usize;
        let statement = slice(clean, before + 1, end);
        let assign = re(r"\s*(?P<dest>[^=;]*?[^=!<>+\-*/%&|^\s])\s*=(?!=)").match_at(statement, 0);
        if assign.is_none()
            || statement.contains(&'{')
            || re(r"\s*(?:if|switch|else|return|case|default)\b").match_at(statement, 0).is_some()
        {
            continue;
        }
        let l = left.iter().collect::<String>();
        let word = re(&format!(r"(?<![\w.>]){l}\b"));
        if word.find_all(statement).len() != 1
            || word.search(slice(clean, end, part.end), 0).is_some()
            || re(&format!(r"(?<![&])&\s*{l}\b")).search(body, 0).is_some()
        {
            continue;
        }
        let start = before + 1 + statement.len() - lstrip(statement).len();
        let line = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if slice(source, line, start).iter().any(|&c| !py_isspace(c)) {
            continue;
        }
        let indent = slice(source, line, start);
        let first = hit[2].unwrap();
        let mut insert = indent.to_vec();
        insert.extend_from_slice(left);
        insert.extend(cs(" += "));
        insert.extend_from_slice(right);
        insert.extend(cs(";\n"));
        let mut head = left.to_vec();
        if slice_from(clean, he).first() == Some(&'+') {
            head.push(' ');
        }
        let child = (cs(FAMILY), edit(source, &[(line, line, insert), (first, he, head)]));
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_operand_accumulate.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
