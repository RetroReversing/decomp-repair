//! range_bound_locals.py: both bounds of a range test in narrow locals of their own, set before the `if`.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, Edit};
use super::wave3_m_util::{fullmatch, lstrip, rstrip, strip};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "range_bound_locals";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_strip(text, start, end)`.
fn strip_span(text: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    loop {
        while start < end && py_isspace(text[start]) {
            start += 1;
        }
        while end > start && py_isspace(text[end - 1]) {
            end -= 1;
        }
        if start < end && text[start] == '(' && matches!(close(text, start, '(', ')'), Some(c) if c == end || c + 1 == end) && text[end - 1] == ')' {
            start += 1;
            end -= 1;
            continue;
        }
        return (start, end);
    }
}

/// `_top(text, start, end, pattern)`: the matches no parenthesis or bracket encloses.
fn top(text: &[char], start: usize, end: usize, pattern: &Regex) -> Vec<Vec<Option<usize>>> {
    let (mut found, mut depth, mut at) = (vec![], 0i64, start);
    for hit in finditer(pattern, text, start, end) {
        let s = hit[0].unwrap();
        for i in at..s {
            depth += (text[i] == '(' || text[i] == '[') as i64 - (text[i] == ')' || text[i] == ']') as i64;
        }
        at = s;
        if depth == 0 {
            found.push(hit);
        }
    }
    found
}

/// `_bound`: `(type, expression)`.
fn bound(source: &[char], clean: &[char], start: usize, end: usize) -> Option<(Text, Text)> {
    let (start, end) = strip_span(clean, start, end);
    let cast = re(r"\(\s*([su](?:8|16))\s*\)\s*").match_at(&clean[..end], start)?;
    let (mut a, mut b) = (cast[1].unwrap(), end);
    if a >= end {
        return None;
    }
    if clean[a] == '(' {
        let c = close(clean, a, '(', ')');
        if !matches!(c, Some(c) if c == end || c + 1 == end) || clean[end - 1] != ')' {
            return None;
        }
        (a, b) = strip_span(clean, a, end);
    } else if fullmatch(&[&cs(IDENT)], 0, strip(&clean[a..end])).is_none() {
        return None;
    }
    let inner = &clean[a..b];
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:M2C_FIELD)\b){IDENT}\s*\(|[?,]"));
    if impure.search(inner, 0).is_some() {
        return None;
    }
    Some((group(clean, &cast, 1).to_vec(), strip(&source[a..b]).to_vec()))
}

type Side = ((Text, Text), Text, (usize, usize));

/// `_term`: both sides of one comparison.
fn term(source: &[char], clean: &[char], start: usize, end: usize) -> Option<Vec<Side>> {
    let (start, end) = strip_span(clean, start, end);
    let rel = re(r"<<|>>|->|(<=|>=|<|>)");
    let relations: Vec<_> = top(clean, start, end, &rel).into_iter().filter(|h| h[2].is_some()).collect();
    if relations.len() != 1 {
        return None;
    }
    let hit = &relations[0];
    let sides = [(start, hit[0].unwrap()), (hit[1].unwrap(), end)];
    let mut out = vec![];
    for number in 0..2 {
        let (a, b) = sides[number];
        let other = sides[1 - number];
        if let Some(bd) = bound(source, clean, a, b) {
            let o = strip_span(clean, other.0, other.1);
            let shared: Text = clean[o.0..o.1].iter().copied().filter(|&c| !py_isspace(c)).collect();
            let seg = &clean[a..b];
            let at = a + seg.len() - lstrip(seg).len();
            out.push((bd, shared, (at, a + rstrip(seg).len())));
        }
    }
    if out.is_empty() { None } else { Some(out) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let mut out = vec![];
    let if_re = re(r"(?<=[;{}])\s*(if)\s*\(");
    let joins_re = re(r"&&|\|\|");
    for found in finditer(&if_re, clean, part.opening, part.end) {
        let opening = found[1].unwrap() - 1;
        let if_start = found[2].unwrap();
        let Some(mut closing) = close(clean, opening, '(', ')') else { continue };
        if clean[closing - 1] != ')' {
            closing += 1;
        }
        let (start, end) = (opening + 1, closing - 1);
        let joins = top(clean, start, end, &joins_re);
        if joins.len() != 1 {
            continue;
        }
        let first = term(source, clean, start, joins[0][0].unwrap());
        let second = term(source, clean, joins[0][1].unwrap(), end);
        let (Some(first), Some(second)) = (first, second) else { continue };
        let mut pair = None;
        'p: for a in &first {
            for b in &second {
                if a.1 == b.1 {
                    pair = Some([a, b]);
                    break 'p;
                }
            }
        }
        let Some(pair) = pair else { continue };
        let mut names = vec![];
        for word in ["range_low", "range_high"] {
            let (mut number, mut candidate) = (1, word.to_string());
            while re(&format!(r"\b{candidate}\b")).search(source, 0).is_some() {
                number += 1;
                candidate = format!("{word}_{number}");
            }
            names.push(candidate);
        }
        let line = (super::csource::rfind_char(source, '\n', if_start) + 1) as usize;
        let seg = &source[line..if_start];
        let ind: Text = seg.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let (mut before, mut declared): (Text, Text) = (vec![], vec![]);
        for (local, p) in names.iter().zip(pair.iter()) {
            before.extend(cs(&format!("{local} = ")));
            before.extend_from_slice(&p.0 .1);
            before.extend(cs(";\n"));
            before.extend_from_slice(&ind);
            declared.extend(cs("\n    "));
            declared.extend_from_slice(&p.0 .0);
            declared.extend(cs(&format!(" {local};")));
        }
        let mut edits: Vec<Edit> = vec![(part.opening + 1, part.opening + 1, declared), (if_start, if_start, before)];
        for (local, p) in names.iter().zip(pair.iter()) {
            edits.push((p.2 .0, p.2 .1, cs(local)));
        }
        out.push((FAMILY.to_string(), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    let _ = (group, st);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "range_bound_locals.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
