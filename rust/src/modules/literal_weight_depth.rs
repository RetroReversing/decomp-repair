//! literal_weight_depth.py: one statement that reads a float literal, wrapped in two (or three) one-shot scopes. Complete.
//! `variants` returns `None` ("ni") when `float()` of a literal cannot be reproduced (a non-ASCII digit, which Python accepts).
use super::integer_repair_support::{edit, view, View};
use super::loop_weight_set_repairs::strip;
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::run_weight_scope::{match_close, units};
use super::cs;

type Text = Vec<char>;
pub const FAMILY: &str = "literal_weight_depth";
pub const LIMIT: usize = 32;
pub const DEPTHS: [usize; 2] = [2, 3];
const LITERAL: &str = r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]?(?![\w.])";
const LOOP: &str = r"\b(?:for|while)\s*\(|\bdo\s*\{";

/// `_loops(part)`: [(start, end)] of the bodies of the function's loops (`do { } while (0)` scopes aside).
pub fn loops(part: &View) -> Vec<(usize, usize)> {
    let clean = &part.clean;
    let mut found = vec![];
    let opening_re = re(r"\s*\{");
    let zero = re(r"\s*while\s*\(\s*0\s*\)");
    for hit in finditer(&re(LOOP), clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let is_do = clean[hs..he].starts_with(&['d', 'o']);
        let opening;
        if is_do {
            opening = he - 1;
        } else {
            let (mut depth, mut at): (isize, usize) = (0, he - 1);
            while at < part.end {
                depth += (clean[at] == '(') as isize - (clean[at] == ')') as isize;
                at += 1;
                if depth == 0 {
                    break;
                }
            }
            match opening_re.match_at(clean, at) {
                Some(m) => opening = m[1].unwrap() - 1,
                None => continue,
            }
        }
        let (mut depth, mut at): (isize, usize) = (0, opening);
        while at < part.end {
            depth += (clean[at] == '{') as isize - (clean[at] == '}') as isize;
            at += 1;
            if depth == 0 {
                break;
            }
        }
        if is_do && zero.match_at(&clean[at.min(clean.len())..], 0).is_some() {
            continue;
        }
        found.push((opening, at));
    }
    let _ = match_close;
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let spans = loops(&part);
    if spans.is_empty() {
        return Some(vec![]);
    }
    let literal = re(LITERAL);
    let mut picked: Vec<(usize, usize, Text)> = vec![];
    for (start, end, text, _, kind) in units(source, name) {
        if kind != 2 || !spans.iter().any(|&(a, b)| a < start && end < b) {
            continue;
        }
        let mut nonzero = false;
        for m in literal.find_all(slice(&part.clean, start, end)) {
            let t = slice(slice(&part.clean, start, end), m[0].unwrap(), m[1].unwrap());
            let t = t.strip_suffix(&['f']).or_else(|| t.strip_suffix(&['F'])).unwrap_or(t);
            let s: String = t.iter().collect();
            if !s.is_ascii() {
                return None;
            }
            let v: f64 = s.parse().ok()?;
            if v != 0.0 {
                nonzero = true;
                break;
            }
        }
        if nonzero {
            picked.push((start, end, strip(&text).to_vec()));
        }
    }
    picked.sort();
    let mut result = vec![];
    for depth in DEPTHS {
        for (start, end, text) in &picked {
            let mut wrapped = cs(&"do { ".repeat(depth));
            wrapped.extend_from_slice(text);
            wrapped.extend(cs(&" } while (0);".repeat(depth)));
            let e: Vec<Edit> = vec![(*start, *end, wrapped)];
            result.push((cs(FAMILY), edit(source, &e)));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if a.len() != 2 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "literal_weight_depth.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
