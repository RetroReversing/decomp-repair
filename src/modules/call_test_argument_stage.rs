//! call_test_argument_stage.py: a call's zero-test argument (`load != 0`) with its load staged in a local before the statement.
use super::csource::{grp, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::BTreeSet;

const FAMILY: &str = "call_test_argument_stage";
const LIMIT: usize = 10;
const PREFIX: &str = "stagedTest";
const ID: &str = r"[A-Za-z_]\w*";
type S = Vec<char>;

fn call_re() -> Regex { rx(&[&cs(&format!(r"\b({ID})\s*\("))], 0) }
const KEYWORDS: &[&str] = &["if", "while", "for", "switch", "return", "sizeof"];
const CAST_WORDS: &[&str] = &["char", "u8", "s8", "u16", "s16", "u32", "s32", "f32", "void", "int", "unsigned", "signed"];

fn is_word(w: &[char], set: &[&str]) -> bool { set.iter().any(|k| w.iter().copied().eq(k.chars())) }

/// `_close(text, start)`: index of the parenthesis closing the one at `start`, or -1.
fn close(text: &[char], start: usize) -> isize {
    let mut depth = 0i64;
    for i in start..text.len() {
        if text[i] == '(' { depth += 1; } else if text[i] == ')' {
            depth -= 1;
            if depth == 0 { return i as isize; }
        }
    }
    -1
}

fn split_args(text: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut at) = (vec![], 0i64, start);
    for i in start..end.min(text.len()) {
        match text[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => { spans.push((at, i)); at = i + 1; }
            _ => {}
        }
    }
    spans.push((at, end));
    spans
}

fn strip_parens(expr: &[char]) -> S {
    let mut e = strip(expr).to_vec();
    while e.first() == Some(&'(') && close(&e, 0) == e.len() as isize - 1 {
        e = strip(&e[1..e.len() - 1]).to_vec();
    }
    e
}

fn contains(t: &[char], p: &str) -> bool {
    let p = cs(p);
    t.windows(p.len()).any(|w| w == &p[..])
}

/// `_test(arg)`: `(loaded expression, 'NULL' or '0')`.
fn test(arg: &[char]) -> Option<(S, &'static str)> {
    let arg = strip_parens(arg);
    let re = rx(&[&cs(r"(?P<e>.+?)\s*!=\s*(?P<z>NULL|0U?|\(\s*void\s*\*\s*\)\s*0)\Z")], DOTALL);
    let m = re.match_at(&arg, 0)?;
    let expr = strip_parens(grp(&arg, &m, re.names["e"]).unwrap());
    if !contains(&expr, "*") && !contains(&expr, "->") && !contains(&expr, "[") { return None; }
    let bad = rx(&[&cs(r"(?<![=!<>])=(?!=)|\+\+|--|\bvolatile\b")], 0);
    if bad.search(&expr, 0).is_some() { return None; }
    let calls = call_re();
    for c in calls.find_all(&expr) {
        let w = grp(&expr, &c, 1).unwrap();
        if !is_word(w, KEYWORDS) && !is_word(w, CAST_WORDS) { return None; }
    }
    let z = grp(&arg, &m, re.names["z"]).unwrap();
    Some((expr, if contains(z, "NULL") || contains(z, "void") { "NULL" } else { "0" }))
}

type Site = (usize, (usize, usize), S, &'static str);

fn sites(source: &[char]) -> Vec<Site> {
    let line_re = rx(&[&cs(r"^[ \t]*(?P<body>[^\n]*)$")], MULTILINE);
    let skip = rx(&[&cs(r"(?:\}\s*)?(?:else\b|for\b|while\b|do\b|case\b|default\b)")], 0);
    let calls = call_re();
    let mut out = vec![];
    for line in line_re.find_all(source) {
        let (ls, le) = (line[0].unwrap(), line[1].unwrap());
        let (bs, be) = (line[line_re.names["body"] * 2].unwrap(), line[line_re.names["body"] * 2 + 1].unwrap());
        let body = &source[bs..be];
        if !matches!(body.last(), Some(';' | '{')) || skip.match_at(body, 0).is_some() { continue; }
        let limited = &source[..le];
        let (mut pos, mut adv) = (bs, false);
        while let Some(c) = calls.search_from(limited, pos, adv) {
            adv = c[1] == c[0];
            pos = c[1].unwrap();
            let w = grp(limited, &c, 1).unwrap();
            if is_word(w, KEYWORDS) || is_word(w, CAST_WORDS) { continue; }
            let open_at = c[1].unwrap() - 1;
            let close_at = close(source, open_at);
            if close_at < 0 || close_at as usize > le { continue; }
            for span in split_args(source, open_at + 1, close_at as usize) {
                if let Some(t) = test(&source[span.0..span.1]) {
                    out.push((ls, span, t.0, t.1));
                }
            }
        }
    }
    out
}

fn body_start(source: &[char], name: &[char]) -> isize {
    if name.is_empty() { return -1; }
    let re = rx(&[&cs(r"^[^\n;]*\b"), &escape(name), &cs(r"\s*\([^;{]*\)\s*\{[ \t]*\n")], MULTILINE);
    re.search(source, 0).map_or(-1, |m| m[1].unwrap() as isize)
}

fn stage(source: &[char], name: &[char], chosen: &[&Site]) -> Option<S> {
    let body = body_start(source, name);
    if body < 0 { return None; }
    let body = body as usize;
    let taken_re = rx(&[&cs(&format!(r"\b{PREFIX}\d+\b"))], 0);
    let taken: BTreeSet<S> = taken_re.find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let mut names: Vec<String> = vec![];
    let mut number = 0usize;
    for _ in chosen {
        while taken.contains(&cs(&format!("{PREFIX}{number}"))) { number += 1; }
        names.push(format!("{PREFIX}{number}"));
        number += 1;
    }
    let pairs: Vec<(&Site, &String)> = chosen.iter().copied().zip(names.iter()).collect();
    let mut text = source.to_vec();
    let starts: BTreeSet<usize> = chosen.iter().map(|s| s.0).collect();
    for &ls in starts.iter().rev() {
        let mut group: Vec<&(&Site, &String)> = pairs.iter().filter(|p| p.0 .0 == ls).collect();
        group.sort_by_key(|p| std::cmp::Reverse(p.0 .1 .0));
        for (site, local) in group.iter().map(|p| (p.0, p.1)) {
            let mut n = text[..site.1 .0.min(text.len())].to_vec();
            n.extend(cs(&format!(" {local} != {}", site.3)));
            n.extend_from_slice(&text[site.1 .1.min(text.len())..]);
            text = n;
        }
        let lead: S = text[ls.min(text.len())..].iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut staged: S = vec![];
        for (site, local) in group.iter().rev().map(|p| (p.0, p.1)) {
            staged.extend_from_slice(&lead);
            staged.extend(cs(&format!("{local} = ")));
            staged.extend_from_slice(&site.2);
            staged.extend(cs(";\n"));
        }
        let mut n = text[..ls].to_vec();
        n.extend(staged);
        n.extend_from_slice(&text[ls..]);
        text = n;
    }
    let mut decls: S = vec![];
    for (site, local) in chosen.iter().zip(names.iter()) {
        decls.extend(cs(&format!("    {}{local};\n", if site.3 == "NULL" { "void *" } else { "s32 " })));
    }
    let mut out = text[..body.min(text.len())].to_vec();
    out.extend(decls);
    out.extend_from_slice(&text[body.min(text.len())..]);
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let b = body_start(source, name);
    let all: Vec<Site> = sites(source).into_iter().filter(|s| (s.0 as isize) > b && b >= 0).collect();
    let mut sets: Vec<Vec<&Site>> = all.iter().map(|s| vec![s]).collect();
    if all.len() > 1 { sets.push(all.iter().collect()); }
    let mut result = vec![];
    for chosen in &sets {
        if let Some(t) = stage(source, name, chosen) {
            if !t.is_empty() && t != source { result.push((cs(FAMILY), t)); }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_test_argument_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
