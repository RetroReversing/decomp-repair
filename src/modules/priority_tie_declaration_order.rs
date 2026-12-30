//! priority_tie_declaration_order.py: a local declared before another of its type, so it wins global.c's tie between them.
//! Complete for `variants(source, name)`. The sibling helpers (`_blocks`, `_depth`, `_line`, `_statement_block`) are
//! reproduced here from declaration_scope_hoist / declaration_scope_sink_repairs.
use super::declaration_scope_sink_repairs::blocks;
use super::integer_repair_support::{edit, view, words, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "priority_tie_declaration_order";
const LIMIT: usize = 8;
const KEYWORDS: [&str; 6] = ["return", "case", "else", "goto", "sizeof", "do"];

#[derive(Clone)]
struct Decl {
    start: usize,
    end: usize,
    ty: (usize, usize),
    name: (usize, usize),
}

fn line_of(clean: &[char], m: &Decl) -> (usize, usize) {
    let start = clean[..m.ty.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let end = (m.end..clean.len()).find(|&i| clean[i] == '\n').map_or(clean.len(), |i| i + 1);
    (start, end)
}

fn count(clean: &[char], c: char, a: usize, b: usize) -> i64 {
    slice(clean, a, b).iter().filter(|&&x| x == c).count() as i64
}

fn statement_block(clean: &[char], all: &[(usize, usize)], position: usize) -> bool {
    let holders = all.iter().filter(|b| b.0 < position && position < b.1);
    let Some(opening) = holders.map(|b| b.0).max() else { return false };
    re(r"\b(?:struct|union|enum)\b[^{};()]*$").search(slice(clean, opening.saturating_sub(120), opening), 0).is_none()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let all = blocks(clean, part.opening, part.end);
    let Some(outer) = all.iter().find(|b| b.0 == part.opening) else { return vec![] };
    let (body_start, body_end) = (part.opening + 1, outer.1);
    let decl_re = re(&format!(r"\s*((?:(?:unsigned|signed|const|register)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]*?)\b({IDENT})\s*;"));
    let control = re(r"\b(?:return|goto|break|continue|case|default|else|typedef|extern|static)\b");
    let (mut top, mut inner): (Vec<Decl>, Vec<Decl>) = (vec![], vec![]);
    // the braces still open, counted on from the declaration before
    let (mut counted, mut open) = (body_start, 0i64);
    for m in finditer(&decl_re, clean, body_start, body_end) {
        let d = Decl { start: m[0].unwrap(), end: m[1].unwrap(), ty: (m[2].unwrap(), m[3].unwrap()), name: (m[4].unwrap(), m[5].unwrap()) };
        let ty = &clean[d.ty.0..d.ty.1];
        let last_word = strip(ty).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).next_back().unwrap_or(&[]);
        if control.search(ty, 0).is_some() || KEYWORDS.iter().any(|k| last_word == &cs(k)[..]) {
            continue;
        }
        let p = &clean[..d.ty.0];
        let mut e = p.len();
        while e > 0 && py_isspace(p[e - 1]) {
            e -= 1;
        }
        if e > 0 && ![';', '{', '}'].contains(&p[e - 1]) {
            continue;
        }
        open += count(clean, '{', counted, d.start) - count(clean, '}', counted, d.start);
        counted = d.start;
        if open == 0 {
            top.push(d);
        } else if statement_block(clean, &all, d.start) {
            inner.push(d);
        }
    }
    if top.is_empty() {
        return vec![];
    }
    let body = slice(clean, body_start, body_end);
    // looked up by name below: listed and searched for, a function with thousands of locals took minutes
    let mut declared: HashMap<Text, usize> = HashMap::new();
    for m in re(&format!(r"(?<![\w.>])({IDENT})[\s*]+({IDENT})\s*[;,\[=](?!=)")).find_all(body) {
        let kind = &body[m[2].unwrap()..m[3].unwrap()];
        if KEYWORDS.iter().any(|k| kind == &cs(k)[..]) {
            continue;
        }
        let local = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        *declared.entry(local).or_insert(0) += 1;
    }
    let declared_count = |n: &[char]| declared.get(n).copied();
    let names = words(body);
    let mut counted: HashMap<Text, i64> = HashMap::new();
    let mut uses = |n: &[char]| {
        *counted.entry(n.to_vec()).or_insert_with(|| {
            let at = names.at.get(n).map_or(&[][..], |v| v.as_slice());
            at.iter().filter(|&&i| i == 0 || !matches!(body[i - 1], '.' | '>')).count() as i64
        })
    };
    let kind = |d: &Decl| -> Text {
        let t = &source[d.ty.0..d.ty.1];
        let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        words.join(&' ')
    };
    let kinds: Vec<(Text, Text)> = top.iter().map(|d| (kind(d), clean[d.name.0..d.name.1].to_vec())).collect();
    let nm = |d: &Decl| clean[d.name.0..d.name.1].to_vec();
    type Cand = ((bool, i64, i64, i64), Decl, Decl);
    let mut candidates: Vec<Cand> = vec![];
    for (is_top, mover) in top.iter().map(|d| (true, d)).chain(inner.iter().map(|d| (false, d))) {
        let mname = nm(mover);
        if declared_count(&mname) != Some(1) || (names.after_amp(&mname) && re(&format!(r"(?&)\s*{}\b", esc(&mname))).search(body, 0).is_some()) {
            continue;
        }
        let mkind = kind(mover);
        for (other, (okind, oname)) in top.iter().zip(&kinds) {
            if other.start == mover.start && is_top {
                continue;
            }
            if *okind != mkind || declared_count(oname) != Some(1) {
                continue;
            }
            if is_top && other.start > mover.start {
                continue;
            }
            let (a, b) = (uses(&mname), uses(oname));
            candidates.push(((is_top, (a - b).abs(), -a.min(b), -(other.start as i64)), mover.clone(), other.clone()));
        }
    }
    candidates.sort_by(|x, y| x.0.cmp(&y.0));
    let mut found: Vec<(String, Text)> = vec![];
    for (_, mover, other) in &candidates {
        let (start, end) = line_of(clean, mover);
        let at = line_of(clean, other).0;
        let indent: Text = source[at.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut text = indent;
        text.extend_from_slice(strip(&source[mover.ty.0..mover.end]));
        text.push('\n');
        let child = edit(source, &[(start, end, vec![]), (at, at, text)]);
        if child != source && found.iter().all(|(_, c)| *c != child) {
            found.push((FAMILY.to_string(), child));
        }
        if found.len() >= LIMIT {
            break;
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "priority_tie_declaration_order.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
