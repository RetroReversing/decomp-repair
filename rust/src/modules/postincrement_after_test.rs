//! postincrement_after_test.py: `if (X++ <op> Y)` rewritten to the plain test with `X++;` after the whole `if`.
//! Complete for every argument.
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, rstrip, slice, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "postincrement_after_test";

/// `_statement_end(clean, at, limit)`.
fn statement_end(clean: &[char], mut at: usize, limit: usize) -> Option<usize> {
    while at < limit && py_isspace(clean[at]) { at += 1; }
    if at >= limit { return None; }
    if clean[at] == '{' { return close(clean, at, '{', '}'); }
    clean[at..limit].iter().position(|&c| c == ';').map(|p| at + p + 1)
}

fn indent(clean: &[char], at: usize) -> usize {
    let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    clean[line..at].iter().take_while(|&&c| py_isspace(c)).count()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let limit = part.end - 1;
    let leaves = re(&format!(r"\b(?:break|continue|goto|return|case|default)\b|\b{IDENT}\s*:(?!:)"));
    let mut result = vec![];
    let body_region = slice(clean, part.opening + 1, limit);
    for statement in finditer(&re(r"\bif\s*\("), body_region, 0, body_region.len()) {
        let start = part.opening + 1 + statement[0].unwrap();
        let previous = rstrip(&clean[..start]);
        match previous.last() { Some(c) if ";{}".contains(*c) => {} _ => continue }
        let opening = part.opening + 1 + statement[1].unwrap() - 1;
        let Some(closing) = close_paren(clean, opening) else { continue };
        let condition = slice(clean, opening + 1, closing - 1);
        let test = fullmatch(&[&cs(&format!(r"\s*\(?\s*({IDENT})\s*\+\+\s*\)?\s*(==|!=|<=|>=|<|>)\s*(.+?)\s*"))], DOTALL, condition);
        let mirrored = fullmatch(&[&cs(&format!(r"\s*(.+?)\s*(==|!=|<=|>=|<|>)\s*\(?\s*({IDENT})\s*\+\+\s*\)?\s*"))], DOTALL, condition);
        let (counter, other, op) = if let Some(t) = &test {
            (grp(condition, t, 1).unwrap(), grp(condition, t, 3).unwrap(), grp(condition, t, 2).unwrap())
        } else if let Some(m) = &mirrored {
            (grp(condition, m, 3).unwrap(), grp(condition, m, 1).unwrap(), grp(condition, m, 2).unwrap())
        } else { continue };
        let cn: String = escape(counter).iter().collect();
        let word = re(&format!(r"(?<![\w.>]){cn}\b"));
        if word.search(other, 0).is_some() || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(other, 0).is_some() || address_taken(part.body(), counter) { continue; }
        let Some(mut end) = statement_end(clean, closing, limit) else { continue };
        if let Some(after) = re(r"\s*else\b").match_at(slice(clean, end, limit), 0) {
            let Some(e) = statement_end(clean, end + after[1].unwrap(), limit) else { continue };
            end = e;
        }
        let arms = slice(clean, closing, end);
        if word.search(arms, 0).is_some() || leaves.search(arms, 0).is_some() { continue; }
        let mut plain: Text = vec![];
        if test.is_some() {
            plain.extend_from_slice(counter); plain.push(' '); plain.extend_from_slice(op); plain.push(' '); plain.extend_from_slice(other);
        } else {
            plain.extend_from_slice(other); plain.push(' '); plain.extend_from_slice(op); plain.push(' '); plain.extend_from_slice(counter);
        }
        let mut tail: Text = cs("\n");
        tail.extend(std::iter::repeat(' ').take(indent(clean, start)));
        tail.extend_from_slice(counter);
        tail.extend(cs("++;"));
        let edits: Vec<Edit> = vec![(opening + 1, closing - 1, plain), (end, end, tail)];
        result.push((cs(FAMILY), edit(source, &edits)));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "postincrement_after_test.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
