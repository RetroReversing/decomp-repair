//! chain_weight_scope.py: a short value chain wrapped in one-shot scopes so it outranks a neighbouring chain in local
//! allocation, with the chain's variable split from a later reuse of its name.
//!
//! Public API (Python names kept): [`statements_in`], [`variants`], plus the helpers [`end_of_statement`], [`runs`], [`wraps`],
//! [`scoped`] and the constants `FAMILY`, `MARK`, `PAIR_LIMIT`, `LIMIT`.
//! Complete for every argument; a flow nested beyond `local_flow::MAX_DEPTH` is handed back (`Err(TooDeep)`, answered `ni`).
use super::integer_repair_support::{edit, locals_for, view, View, IDENT};
use super::local_flow::TooDeep;
use super::pattern_repairs::{close, group, re, slice, Edit};
use super::phase_lifetime_repairs;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "chain_weight_scope";
pub const MARK: &str = "/*__repair_chain_scope*/";
pub const PAIR_LIMIT: usize = 3;
pub const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn control() -> crate::pyre::Regex {
    re(r"(?:if|for|while|switch|do|else|return|goto|break|continue|case|default)\b")
}

/// `_end_of_statement(clean, pos, limit)`: the index after the statement starting at `pos` (a block, a control statement
/// with its `else`s, or one `;`).
pub fn end_of_statement(clean: &[char], mut pos: usize, limit: usize) -> Option<usize> {
    let limit = limit.min(clean.len());
    while pos < limit && py_isspace(clean[pos]) {
        pos += 1;
    }
    if pos >= limit {
        return None;
    }
    if clean[pos] == '{' {
        return close(clean, pos, '{', '}');
    }
    if let Some(m) = control().match_at(clean, pos) {
        let text: String = slice(clean, m[0].unwrap(), m[1].unwrap()).iter().collect();
        if matches!(text.as_str(), "if" | "for" | "while" | "switch") {
            let paren = clean.iter().skip(pos).position(|&c| c == '(').map(|p| p + pos);
            let mut end = match paren {
                Some(p) => close(clean, p, '(', ')'),
                None => None,
            };
            end?;
            end = end_of_statement(clean, end.unwrap(), limit);
            while let Some(e) = end {
                let Some(more) = re(r"\s*else\b").match_at(slice(clean, e, limit), 0) else { break };
                end = end_of_statement(clean, e + more[1].unwrap(), limit);
            }
            return end;
        }
        if text == "do" {
            let end = end_of_statement(clean, pos + 2, limit);
            let tail = match end {
                Some(e) => re(r"\s*while\s*\(").match_at(slice(clean, e, limit), 0),
                None => None,
            };
            let tail = tail?;
            let paren = end.unwrap() + tail[1].unwrap() - 1;
            let end = close(clean, paren, '(', ')');
            let semi = match end {
                Some(e) => re(r"\s*;").match_at(slice(clean, e, limit), 0),
                None => None,
            };
            return semi.map(|s| end.unwrap() + s[1].unwrap());
        }
    }
    let mut depth = 0i64;
    for i in pos..limit {
        let c = clean[i];
        depth += "([".contains(c) as i64 - ")]".contains(c) as i64;
        if c == ';' && depth == 0 {
            return Some(i + 1);
        }
        if c == '{' || c == '}' {
            return None;
        }
    }
    None
}

/// `statements_in(clean, start, limit)`: the statements of the block between `start` and `limit` (at its own level):
/// `(start, end, simple)` with `simple` for one `v = expr;`-like statement (no call, no `++`, no control flow, no label).
pub fn statements_in(clean: &[char], start: usize, limit: usize) -> Vec<(usize, usize, bool)> {
    let limit = limit.min(clean.len());
    let (mut found, mut pos) = (vec![], start);
    let label = re(&format!(r"{IDENT}\s*:(?!:)"));
    let call = re(&format!(r"(?<![\w.>])(?!sizeof\b){IDENT}\s*\("));
    loop {
        while pos < limit && py_isspace(clean[pos]) {
            pos += 1;
        }
        if pos >= limit {
            return found;
        }
        let Some(end) = end_of_statement(clean, pos, limit) else { return found };
        let text = slice(clean, pos, end);
        let simple = text.last() == Some(&';')
            && !text.contains(&'{')
            && control().match_at(text, 0).is_none()
            && label.match_at(text, 0).is_none()
            && call.search(text, 0).is_none()
            && !text.windows(2).any(|w| w == ['+', '+'])
            && !text.windows(2).any(|w| w == ['-', '-']);
        found.push((pos, end, simple));
        pos = end;
    }
}

/// `_runs(statements)`: the index runs of three or more consecutive simple statements.
pub fn runs(statements: &[(usize, usize, bool)]) -> Vec<Vec<usize>> {
    let (mut out, mut run): (Vec<Vec<usize>>, Vec<usize>) = (vec![], vec![]);
    for (index, s) in statements.iter().enumerate() {
        if s.2 {
            run.push(index);
        } else {
            if run.len() >= 3 {
                out.push(run.clone());
            }
            run.clear();
        }
    }
    if run.len() >= 3 {
        out.push(run);
    }
    out
}

/// `_wraps(source, part, scalars)`: `(variable, [two scopes])` for each chain: the definition with a neighbour, and the reader.
pub fn wraps(source: &[char], part: &View, scalars: &BTreeSet<Text>) -> Vec<(Text, Vec<Edit>)> {
    let statements = statements_in(&part.clean, part.opening + 1, part.end - 1);
    let mut out = vec![];
    let assign = re(&format!(r"({IDENT})\s*=(?!=)\s*([^;]*);\Z"));
    for run in runs(&statements) {
        for (position, &index) in run.iter().enumerate() {
            let (start, end, _) = statements[index];
            let text = slice(&part.clean, start, end);
            let Some(hit) = assign.match_at(text, 0) else { continue };
            let v = group(text, &hit, 1);
            let word = re(&format!(r"(?<![\w.>]){}\b", esc(v)));
            if !scalars.contains(v) || word.search(group(text, &hit, 2), 0).is_some() {
                continue;
            }
            let readers: Vec<usize> = run
                .iter()
                .skip(position + 2)
                .copied()
                .filter(|&r| word.search(slice(&part.clean, statements[r].0, statements[r].1), 0).is_some())
                .collect();
            let Some(&reader) = readers.first() else { continue };
            let mut definitions: Vec<(usize, usize)> = vec![];
            if index + 1 < reader && run.contains(&(index + 1)) {
                definitions.push((index, index + 1));
            }
            if position > 0 && run[position - 1] + 1 == index {
                definitions.push((index - 1, index));
            }
            let mut users = vec![(reader, reader)];
            if run.contains(&(reader + 1)) {
                users.push((reader, reader + 1));
            }
            for first in &definitions {
                for second in &users {
                    let mut scopes: Vec<Edit> = vec![];
                    for &(low, high) in [first, second] {
                        let (low_start, high_end) = (statements[low].0, statements[high].1);
                        let mut r = cs(MARK);
                        r.extend(cs("do { "));
                        r.extend_from_slice(super::csource::strip(slice(source, low_start, high_end)));
                        r.extend(cs(" } while (0);"));
                        scopes.push((low_start, high_end, r));
                    }
                    out.push((v.to_vec(), scopes));
                }
            }
        }
    }
    out
}

/// `_scoped(source, name)`: `(variable, new_source)` for each distinct scoped rewrite.
pub fn scoped(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mark = cs(MARK);
    if source.windows(mark.len()).any(|w| w == mark.as_slice()) {
        return vec![];
    }
    if re(r"\b(?:asm|__asm__|setjmp|longjmp|volatile)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let scalars: BTreeSet<Text> = locals_for(&part).iter().map(|d| d.name(&part).to_vec()).collect();
    let (mut result, mut seen): (Vec<(Text, Text)>, Vec<Text>) = (vec![], vec![]);
    for (variable, scopes) in wraps(source, &part, &scalars).into_iter().take(PAIR_LIMIT * 4) {
        let text = edit(source, &scopes);
        if !seen.contains(&text) {
            seen.push(text.clone());
            result.push((variable, text));
        }
    }
    result
}

/// `variants(source, name, header='')`: `(family, new_source)` pairs, at most [`LIMIT`].
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, TooDeep> {
    let mut out: Vec<(&'static str, Text)> = scoped(source, name).into_iter().map(|(_, t)| (FAMILY, t)).collect();
    for split in phase_lifetime_repairs::splits(source, name, header)?.into_iter().take(PAIR_LIMIT) {
        out.extend(scoped(&split, name).into_iter().map(|(_, t)| (FAMILY, t)));
    }
    out.truncate(LIMIT);
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "chain_weight_scope.variants" if a.len() == 3 => {
            let (source, n, header) = (text(a[0]), text(a[1]), text(a[2]));
            Some(match variants(&source, &n, &header) {
                Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                Err(_) => "ni".into(),
            })
        }
        _ => Some("ni".into()),
    }
}
