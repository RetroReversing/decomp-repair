//! macro_cast_argument_move.py: a narrowing cast on a macro's argument at every call, moved into the macro's other uses of that parameter.
use super::c_scan::close;
use super::csource::blank;
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

const FAMILY: &str = "macro_cast_argument_move";
const FAMILY_ALL: &str = "macro_cast_argument_move_all";
const ID: &str = r"[A-Za-z_]\w*";

type Out = Vec<(&'static str, Vec<char>)>;

/// `_python_split`: the top-level comma-separated pieces of an argument list (the pure-Python loop; the kernel is not built).
fn split(t: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, &c) in t.iter().enumerate() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => { out.push((start, i)); start = i + 1; }
            _ => {}
        }
    }
    out.push((start, t.len()));
    out
}

fn fullmatch_id(p: &[char]) -> bool { fullmatch(&[&cs(ID)], 0, p).is_some() }

fn single(source: &[char]) -> Out {
    let clean = blank(source);
    let define = rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+(?P<name>{ID})\((?P<params>[^)]*)\)(?P<body>(?:\\\n|[^\n])*)"))], MULTILINE);
    let cast_re = rx(&[&cs(&format!(r"^\s*\(\s*(?P<t>[su](?:8|16))\s*\)\s*(?P<x>{ID})\s*$"))], 0);
    let mut blanked = clean.clone();
    let macros = define.find_all(&clean);
    for d in &macros {
        let (a, b) = span(d, 0);
        for i in a..b { if clean[i] != '\n' { blanked[i] = ' '; } }
    }
    let mut out: Out = vec![];
    for d in &macros {
        let (_, dend) = span(d, 0);
        let params: Vec<Vec<char>> = clean[span(d, 2).0..span(d, 2).1].split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        let body_at = d[6].unwrap();
        let body = &source[body_at..dend];
        let mname = grp(&clean, d, 1).unwrap().to_vec();
        // `_calls`
        let call_re = rx(&[&cs(r"(?<![\w.>])"), &escape(&mname), &cs(r"\s*\(")], 0);
        let mut calls = vec![];
        for m in call_re.find_all(&blanked) {
            let e = m[1].unwrap();
            let shut = close(&blanked, e as isize - 1, &cs("("), &cs(")")).unwrap();
            if shut > 0 { calls.push((e, shut as usize)); }
        }
        if calls.is_empty() { continue; }
        for (k, p) in params.iter().enumerate() {
            if !fullmatch_id(p) { continue; }
            let pe = escape(p);
            if rx(&[&cs(r"_SHIFTL\(\s*\(?\s*"), &pe, &cs(r"\b")], 0).search(body, 0).is_none() { continue; }
            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
            let mut types: BTreeSet<Option<Vec<char>>> = BTreeSet::new();
            for &(lo, hi) in &calls {
                let pieces = split(&clean[lo..hi]);
                if pieces.len() != params.len() { types.insert(None); break; }
                let (a, b) = pieces[k];
                let Some(c) = cast_re.match_at(&source[lo + a..lo + b], 0) else { types.insert(None); break };
                let txt = &source[lo + a..lo + b];
                types.insert(Some(grp(txt, &c, 1).unwrap().to_vec()));
                let lead = txt.len() - lstrip(txt).len();
                let trail = txt.len() - rstrip(txt).len();
                edits.push((lo + a + lead, lo + b - trail, grp(txt, &c, 2).unwrap().to_vec()));
            }
            if types.len() != 1 || types.contains(&None) { continue; }
            let t = types.into_iter().next().unwrap().unwrap();
            let others = rx(&[&cs(r"(?<![\w.>])(?<!_SHIFTL\()(?<!_SHIFTL\( )(?<!_SHIFTL\(\()(?<!_SHIFTL\(\( )"), &pe, &cs(r"\b")], 0);
            let repl = join(&[&cs("(("), &t, &cs(")("), p, &cs("))")]);
            let new_body = sub(&others, &repl, body, 0);
            if new_body == body { continue; }
            edits.push((body_at, dend, new_body));
            edits.sort();
            let mut edited = source.to_vec();
            for (lo, hi, text) in edits.iter().rev() {
                edited = join(&[&edited[..*lo], text, &edited[*hi..]]);
            }
            out.push((FAMILY, edited));
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = single(source).into_iter().map(|(f, t)| (cs(f), t)).collect();
    let (mut combined, mut steps) = (source.to_vec(), 0);
    while steps < 8 {
        let more = single(&combined);
        let Some(first) = more.into_iter().next() else { break };
        combined = first.1;
        steps += 1;
    }
    if steps > 1 { out.push((cs(FAMILY_ALL), combined)); }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_cast_argument_move.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
