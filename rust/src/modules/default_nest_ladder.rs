//! default_nest_ladder.py: a nest of overwritten defaults written back as the `else if` ladder it came from.
//! Complete for every argument.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, group, negate, re, rstrip, slice};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Span = (usize, usize);

const FAMILY: &str = "default_nest_ladder";
const LIMIT: usize = 4;

fn skip(clean: &[char], mut at: usize) -> usize {
    while at < clean.len() && py_isspace(clean[at]) {
        at += 1;
    }
    at
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn starts_at(t: &[char], at: usize, p: &str) -> bool {
    let p = cs(p);
    t.len() >= at + p.len() && t[at..at + p.len()] == p[..]
}

/// `_assign(clean, at, var)`: `((start, end) of EXPR, position after the ;)`.
fn assign(clean: &[char], at: usize, var: &[char]) -> Option<(Span, usize)> {
    let hit = re(&format!(r"{}\s*=(?!=)\s*", esc(var))).match_at(clean, at)?;
    let he = hit[1].unwrap();
    let stop = he + clean.get(he..)?.iter().position(|&c| c == ';')?;
    if slice(clean, he, stop).iter().any(|&c| c == '{' || c == '}') {
        return None;
    }
    Some(((he, stop), stop + 1))
}

type Level = (Vec<(Span, Span)>, Span);

/// `_level(clean, start, end, var)`.
fn level(clean: &[char], start: usize, end: usize, var: &[char]) -> Option<Level> {
    let (value, at) = assign(clean, skip(clean, start), var)?;
    let v = esc(var);
    if re(&format!(r"(?<![\w.>]){v}\b")).search(slice(clean, value.0, value.1), 0).is_some() {
        return None;
    }
    let at = skip(clean, at);
    if at >= end {
        return Some((vec![], value));
    }
    let test = test(clean, at, var)?;
    let constant = re(&format!(r"\(?\s*-?\s*(?:{NUMBER})\s*\)?\Z"));
    if skip(clean, test.2) < end || constant.match_at(strip(slice(clean, value.0, value.1)), 0).is_none() {
        return None;
    }
    let below = level(clean, test.1 + 1, test.2 - 1, var)?;
    let mut arms = vec![(test.0, value)];
    arms.extend(below.0);
    Some((arms, below.1))
}

/// `_test(clean, at, var)`: `((start, end) of c, position of {, position after })`.
fn test(clean: &[char], at: usize, var: &[char]) -> Option<(Span, usize, usize)> {
    let hit = re(r"if\s*\(").match_at(clean, at)?;
    let he = hit[1].unwrap();
    let shut = close_paren(clean, he - 1)?;
    let wh = (he, shut - 1);
    let condition = slice(clean, wh.0, wh.1);
    if re(&format!(r"(?<![\w.>]){}\b|\+\+|--|(?<![=!<>])=(?!=)", esc(var))).search(condition, 0).is_some() {
        return None;
    }
    let brace = skip(clean, shut);
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let done = close(clean, brace, '{', '}')?;
    if starts_at(clean, skip(clean, done), "else") {
        return None;
    }
    Some((wh, brace, done))
}

/// `_opposite(condition)`.
fn opposite(condition: &[char]) -> Text {
    let mut condition: Text = strip(condition).to_vec();
    if condition.first() == Some(&'!') {
        let rest: Text = strip(&condition[1..]).to_vec();
        if rest.first() == Some(&'(') && close_paren(&rest, 0) == Some(rest.len()) {
            return strip(&rest[1..rest.len() - 1]).to_vec();
        }
        if re(&format!(r"{IDENT}\Z")).match_at(&rest, 0).is_some() {
            return rest;
        }
    }
    while condition.first() == Some(&'(') && close_paren(&condition, 0) == Some(condition.len()) {
        condition = strip(&condition[1..condition.len() - 1]).to_vec();
    }
    match negate(&condition) {
        Some(n) if !n.is_empty() => n,
        _ => {
            let mut o = cs("!(");
            o.extend(condition);
            o.push(')');
            o
        }
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut found: Vec<(usize, usize, Text, Vec<(Span, Span)>, Span)> = vec![];
    let region = slice(clean, part.opening, part.end);
    let pat = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)[^;{{}}]*;\s*if\s*\("));
    for hit in pat.find_all(region) {
        let var = group(region, &hit, 1).to_vec();
        let start = part.opening + hit[0].unwrap();
        let before = rstrip(slice(clean, 0, start));
        if let Some(c) = before.last() {
            if !matches!(c, ';' | '{' | '}') {
                continue;
            }
        }
        let semi = start + clean[start..].iter().position(|&c| c == ';').unwrap();
        let Some(t) = test(clean, skip(clean, semi + 1), &var) else { continue };
        let Some(arms) = level(clean, start, t.2, &var) else { continue };
        if arms.0.len() < 2 || found.iter().any(|f| f.0 <= start && start < f.1) {
            continue;
        }
        found.push((start, t.2, var, arms.0, arms.1));
    }
    let mut out = vec![];
    for (start, stop, var, arms, otherwise) in found.into_iter().take(LIMIT) {
        let ls = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: String = slice(source, ls, start).iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let v: String = var.iter().collect();
        let mut text: Text = vec![];
        for ((a, b), (c, d)) in arms {
            let head = format!("if ({})", opposite(slice(source, a, b)).iter().collect::<String>());
            let val: String = strip(slice(source, c, d)).iter().collect();
            text.extend(cs(&format!("{head} {{\n{indent}    {v} = {val};\n{indent}}} else ")));
        }
        let val: String = strip(slice(source, otherwise.0, otherwise.1)).iter().collect();
        text.extend(cs(&format!("{{\n{indent}    {v} = {val};\n{indent}}}")));
        out.push((cs(FAMILY), edit(source, &[(start, stop, text)])));
    }
    
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_nest_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => Some("ni".into()),
    }
}
