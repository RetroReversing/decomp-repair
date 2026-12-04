//! loop_table_index_local.py: a table read inside a loop whose index is an expression, with the index named in a
//! local first.
use super::csource::{blank, find, rfind_char, strip};
use super::pattern_repairs::{close, group, re, rstrip, slice};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "loop_table_index_local";
const LIMIT: usize = 6;

/// `_blocks(clean, start, end)`: `(open, close)` of each balanced `{}` pair in `clean[start:end]`, by closing position.
fn blocks(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut stack, mut found) = (vec![], vec![]);
    for position in start..end.min(clean.len()) {
        if clean[position] == '{' {
            stack.push(position);
        } else if clean[position] == '}' {
            if let Some(o) = stack.pop() {
                found.push((o, position));
            }
        }
    }
    found
}

/// `_is_loop_body(clean, opening)`.
fn is_loop_body(clean: &[char], opening: usize) -> bool {
    let head = rstrip(&clean[..opening]);
    head.ends_with(&cs("do")) || re(r"\b(?:for|while)\s*\([^{};]*\)$").search(head, 0).is_some()
}

/// `_statement_start(body, at)`.
fn statement_start(body: &[char]) -> usize {
    let (mut depth, mut start) = (0i32, 0);
    for (i, &ch) in body.iter().enumerate() {
        depth += (ch == '(') as i32 - (ch == ')') as i32;
        if depth == 0 && (ch == ';' || ch == '{' || ch == '}') {
            start = i + 1;
        }
    }
    start
}

/// `_index_end(clean, at)`: where the group opened before `((char *)` closes, `None` at a `;`, `{` or `}`.
fn index_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 1i32;
    for i in at..clean.len() {
        match clean[i] {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let loops: Vec<(usize, usize)> = blocks(&clean, opening + 1, end - 1).into_iter().filter(|&(a, _)| is_loop_body(&clean, a)).collect();
    let read = re(r"\*\s*\(\(\s*[A-Za-z_][\w \t]*?\s*\*\s*\)\s*\(\(\(\s*(?:unsigned\s+)?char\s*\*\s*\)\s*\(\s*&\s*([A-Za-z_]\w*)\s*\)\s*\)\s*\+\s*");
    let mut result = vec![];
    let mut seen: BTreeSet<(Text, Text)> = BTreeSet::new();
    for hit in super::pattern_repairs::finditer(&read, &clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !loops.iter().any(|&(a, b)| a < hs && hs < b) {
            continue;
        }
        let Some(stop) = index_end(&clean, he) else { continue };
        let index = strip(slice(source, he, stop)).to_vec();
        if re(r"[-+*/<>&|^%]").search(&index, 0).is_none()
            || re(r"\+\+|--|(?<![=!<>])=(?!=)").search(&index, 0).is_some()
            || re(r"\b[A-Za-z_]\w*\s*\(").search(&index, 0).is_some()
        {
            continue;
        }
        let sym = group(&clean, &hit, 1).to_vec();
        let mut local = cs("__index_");
        local.extend_from_slice(&sym);
        let local_s: String = escape(&local).iter().collect();
        if re(&format!(r"\b{local_s}\b")).search(source, 0).is_some() || seen.contains(&(sym.clone(), index.clone())) {
            continue;
        }
        seen.insert((sym, index.clone()));
        let mut at = opening + 1 + statement_start(slice(&clean, opening + 1, hs));
        at += clean[at.min(clean.len())..].iter().take_while(|&&c| py_isspace(c)).count();
        if re(r"\belse\s*$").search(&clean[..at.min(clean.len())], 0).is_some() || re(r"else\b").match_at(&clean[at.min(clean.len())..], 0).is_some() || at >= hs {
            continue;
        }
        let line = (rfind_char(source, '\n', at) + 1) as usize;
        let indent: Text = source[line..at].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut text = source[..he].to_vec();
        text.extend_from_slice(&local);
        text.extend_from_slice(&source[stop..]);
        let mut ins = local.clone();
        ins.extend(cs(" = "));
        ins.extend_from_slice(&index);
        ins.extend(cs(";\n"));
        ins.extend_from_slice(&indent);
        let mut t2 = text[..at].to_vec();
        t2.extend(ins);
        t2.extend_from_slice(&text[at..]);
        let mut t3 = t2[..opening + 1].to_vec();
        t3.extend(cs("\n  s32 "));
        t3.extend_from_slice(&local);
        t3.push(';');
        t3.extend_from_slice(&t2[opening + 1..]);
        result.push((FAMILY.to_string(), t3));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_table_index_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
