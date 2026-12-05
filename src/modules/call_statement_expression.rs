//! call_statement_expression.py: a store through a computed address whose value contains a call, the call written as
//! a GNU statement expression. Complete for every argument.
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{re, slice, slice_from};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;

const WRAPPED: &str = "call_statement_expression";
const LIMIT: usize = 8;

fn statements(clean: &[char], begin: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut start, mut depth, mut out) = (begin, 0i64, vec![]);
    for at in begin..end.min(clean.len()) {
        let c = clean[at];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
        } else if depth == 0 && (c == '{' || c == '}' || c == ';') {
            if c == ';' {
                out.push((start, at));
            }
            start = at + 1;
        }
    }
    out
}

fn closing(text: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for at in opening..text.len() {
        depth += (text[at] == '(') as i64 - (text[at] == ')') as i64;
        if depth == 0 {
            return Some(at);
        }
    }
    None
}

fn calls(text: &[char], offset: usize) -> Vec<(usize, usize)> {
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let stmt_open = re(r"\(\{\s*$");
    let (mut found, mut covered) = (vec![], 0usize);
    let mut at = 0usize;
    let mut adv = false;
    while let Some(hit) = call.search_from(text, at, adv) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        adv = e == s;
        at = e;
        let callee: String = grp(text, &hit, 1).unwrap().iter().collect();
        if s < covered || ["sizeof", "if", "for", "while", "switch", "return", "do", "else"].contains(&callee.as_str()) || callee.starts_with("M2C_") {
            continue;
        }
        let Some(close) = closing(text, e - 1) else { return vec![] };
        if stmt_open.search(&text[..s], 0).is_some() {
            return vec![];
        }
        found.push((offset + s, offset + close + 1));
        covered = close + 1;
    }
    found
}

fn sites(part: &View) -> Vec<Vec<(usize, usize)>> {
    let assign = re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    let lead = re(r"^\s*(?:(?:case\b[^:]*|default)\s*:\s*)*");
    let shape = re(r"\[|->|\.|^\s*\*");
    let mut out = vec![];
    for (start, stop) in statements(&part.clean, part.opening + 1, part.end - 1) {
        let text = slice(&part.clean, start, stop);
        let Some(assigned) = assign.search(text, 0) else { continue };
        let before = &text[..assigned[0].unwrap()];
        let left = match lead.match_at(before, 0) {
            Some(m) => &before[m[1].unwrap()..],
            None => before,
        };
        if shape.search(left, 0).is_none() {
            continue;
        }
        let c = calls(slice_from(text, assigned[1].unwrap()), start + assigned[1].unwrap());
        if !c.is_empty() {
            out.push(c);
        }
    }
    out
}

fn wrap(source: &[char], calls: &[(usize, usize)]) -> Text {
    let mut sorted = calls.to_vec();
    sorted.sort();
    let mut text = source.to_vec();
    for &(start, end) in sorted.iter().rev() {
        let mut t = text[..start].to_vec();
        t.extend(cs("({ "));
        t.extend_from_slice(&text[start..end]);
        t.extend(cs("; })"));
        t.extend_from_slice(&text[end..]);
        text = t;
    }
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let sites: Vec<_> = sites(&part).into_iter().take(LIMIT).collect();
    let mut results: Vec<(String, Text)> = sites.iter().map(|c| (WRAPPED.to_string(), wrap(source, c))).collect();
    if sites.len() > 1 {
        let all: Vec<(usize, usize)> = sites.iter().flatten().copied().collect();
        results.push((WRAPPED.to_string(), wrap(source, &all)));
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_statement_expression.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
