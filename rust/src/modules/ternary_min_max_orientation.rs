//! ternary_min_max_orientation.py: `(A > B) ? B : A` written the way gcc 2.7.2's fold recognises as a minimum or maximum.
use super::csource::{find, strip, sub};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;
use std::sync::OnceLock;

type Text = Vec<char>;

const FAMILY: &str = "ternary_min_max_orientation";
const LIMIT: usize = 4;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn negate(op: &str) -> &'static str {
    match op { ">" => "<=", ">=" => "<", "<" => ">=", _ => ">" }
}
fn mirror(op: &str) -> &'static str {
    match op { ">" => "<", ">=" => "<=", "<" => ">", _ => ">=" }
}

fn compare() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"^(.+?)\s*(<=|>=|<|>)\s*(.+)$")], DOTALL))
}
fn float() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\b(?:f32|f64|float|double)\b|\d\.\d|\d[fF]\b")], 0))
}
fn bad() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\+\+|--|[^=!<>]=[^=]|\w\s*\(|\?|:|&&|\|\|")], 0))
}

/// The index just past the group that opens at `at` (`(` or `[`), `None` when it never closes.
fn balanced(t: &[char], at: usize) -> Option<usize> {
    let mut depth: i32 = 0;
    for i in at..t.len() {
        depth += (t[i] == '(' || t[i] == '[') as i32;
        depth -= (t[i] == ')' || t[i] == ']') as i32;
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

fn strip_operand(operand: &[char]) -> Text {
    let mut o = strip(operand).to_vec();
    while o.first() == Some(&'(') && balanced(&o, 0) == Some(o.len()) {
        o = strip(&o[1..o.len() - 1]).to_vec();
    }
    sub(&rx(&[&cs(r"\s+")], 0), &o, &cs(" "))
}

fn simple(o: &[char]) -> bool {
    !o.is_empty() && bad().search(o, 0).is_none() && float().search(o, 0).is_none()
}

/// The end of the arm that starts at `at`: the first `:`, `)`, `;` or `,` outside any brackets.
fn arm_end(t: &[char], at: usize) -> usize {
    let mut depth = 0;
    for i in at..t.len() {
        let c = t[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            if depth == 0 {
                return i;
            }
            depth -= 1;
        } else if depth == 0 && (c == ':' || c == ';' || c == ',') {
            return i;
        }
    }
    t.len()
}

fn sites(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, Text, String, Text)> {
    let mut found = vec![];
    for q in start..end {
        if clean[q] != '?' {
            continue;
        }
        let mut be = q;
        while be > start && py_isspace(clean[be - 1]) {
            be -= 1;
        }
        if be == start || clean[be - 1] != ')' {
            continue;
        }
        let close = be - 1;
        let (mut depth, mut opening) = (0i32, None);
        let mut index = close as isize;
        while index >= start as isize {
            let c = clean[index as usize];
            depth += (c == ')') as i32;
            depth -= (c == '(') as i32;
            if depth == 0 {
                opening = Some(index as usize);
                break;
            }
            index -= 1;
        }
        let Some(opening) = opening else { continue };
        let inner = strip(&clean[opening + 1..close]);
        let Some(hit) = compare().match_at(inner, 0) else { continue };
        let ga = &inner[hit[2].unwrap()..hit[3].unwrap()];
        let gb = &inner[hit[6].unwrap()..hit[7].unwrap()];
        if !simple(ga) || !simple(gb) {
            continue;
        }
        let first_end = arm_end(clean, q + 1);
        if first_end >= end || clean[first_end] != ':' {
            continue;
        }
        let second_end = arm_end(clean, first_end + 1);
        let (a, b) = (strip(ga).to_vec(), strip(gb).to_vec());
        if strip_operand(&clean[q + 1..first_end]) == strip_operand(&b) && strip_operand(&clean[first_end + 1..second_end]) == strip_operand(&a) {
            let op: String = inner[hit[4].unwrap()..hit[5].unwrap()].iter().collect();
            found.push((opening, second_end, a, op, b));
        }
    }
    found
}

/// `variants(source, name)`: `[(family, new_source)]`, at most 8.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let span = find(source, name);
    let mut spans = vec![];
    if let Some(s) = span {
        spans.push(s);
    }
    let define = rx(&[&cs(r"^[ \t]*#[ \t]*define\b[^\n]*(?:\\\n[^\n]*)*")], MULTILINE);
    for line in define.find_all(source) {
        spans.push((line[0].unwrap(), line[1].unwrap()));
    }
    if span.is_none() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    for (start, end) in spans {
        for (opening, stop, a, op, b) in sites(source, start, end) {
            let first = cat(&[&cs("("), &a, &cs(" "), &cs(negate(&op)), &cs(" "), &b, &cs(") ? "), &a, &cs(" : "), &b]);
            let second = cat(&[&cs("("), &b, &cs(" "), &cs(mirror(&op)), &cs(" "), &a, &cs(") ? "), &b, &cs(" : "), &a]);
            for text in [first, second] {
                let t = cat(&[&source[..opening], &text, &source[stop..]]);
                if !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    out.truncate(LIMIT * 2);
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ternary_min_max_orientation.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
