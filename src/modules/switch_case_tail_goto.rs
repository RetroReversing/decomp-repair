//! switch_case_tail_goto.py: a `switch` case whose last statement repeats the whole body of another case, written as a jump to that case.
//! `variants(source, name, header='')` (the header is unused by the Python too).
use super::csource::{rfind_char, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{lstrip, re};
use super::cs;
use crate::scan::py_isalnum;

type Text = Vec<char>;
const FAMILY: &str = "switch_case_tail_goto";
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_python_match(clean, opening)`: the index of the `}` closing the `{` at `opening`.
fn match_brace(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn labels(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let label = re(r"(?:case\b[^:;{}]*|default\s*):");
    let lead = re(r"\b(?:case|default)\b");
    let (mut found, mut depth, mut index) = (vec![], 0i64, start);
    while index < end {
        let c = clean[index];
        if matches!(c, '(' | '{' | '[') {
            depth += 1;
        } else if matches!(c, ')' | '}' | ']') {
            depth -= 1;
        } else if depth == 0
            && lead.match_at(&clean[index..(index + 8).min(clean.len())], 0).is_some()
            && (index == 0 || !(py_isalnum(clean[index - 1]) || clean[index - 1] == '_'))
        {
            if let Some(m) = label.match_at(clean, index) {
                let e = m[1].unwrap();
                found.push((index, e));
                index = e;
                continue;
            }
        }
        index += 1;
    }
    found
}

fn segments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let ls = labels(clean, start, end);
    let mut out = vec![];
    for (number, &(_, label_end)) in ls.iter().enumerate() {
        let stop = if number + 1 < ls.len() { ls[number + 1].0 } else { end };
        if !strip(&clean[label_end.min(stop)..stop]).is_empty() {
            out.push((label_end, stop));
        }
    }
    out
}

fn norm(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn simple(statement: &[char]) -> bool {
    re(r"\b(?:goto|return|break|continue|case|default|if|else|for|while|do|switch)\b").search(statement, 0).is_none()
        && !statement.contains(&'{')
        && !statement.contains(&'}')
}

fn fresh_label(source: &[char]) -> String {
    let (mut name, mut number) = ("shared_tail".to_string(), 1);
    while re(&format!(r"\b{name}\b")).search(source, 0).is_some() {
        number += 1;
        name = format!("shared_tail_{number}");
    }
    name
}

struct Tail {
    seg_start: usize,
    start: usize,
    stop: usize,
    statement: Text,
    seg_text_start: usize,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut children: Vec<Text> = vec![];
    let tail_rx = re(r"(?P<statement>[^;{}:]+;)\s*break\s*;(?=\s*$)");
    let gs = tail_rx.names["statement"];
    let plain = re(&format!(r"^\s*(?P<label>{IDENT})\s*:(?!:)\s*"));
    for found in re(r"\bswitch\s*\(").find_all(&clean[part.opening..part.end]) {
        let head = part.opening + found[0].unwrap();
        let Some(opening) = clean[head..].iter().position(|&c| c == '{').map(|i| head + i) else { continue };
        let closing = match match_brace(clean, opening) {
            Some(c) if c <= part.end => c,
            _ => continue,
        };
        let mut tails: Vec<Tail> = vec![];
        for (seg_start, seg_end) in segments(clean, opening + 1, closing) {
            let text = &clean[seg_start..seg_end];
            let Some(tail) = tail_rx.search(text, 0) else { continue };
            let statement = &text[tail[2 * gs].unwrap()..tail[2 * gs + 1].unwrap()];
            if !simple(statement) {
                continue;
            }
            let lead = statement.len() - lstrip(statement).len();
            tails.push(Tail {
                seg_start,
                start: seg_start + tail[2 * gs].unwrap() + lead,
                stop: seg_start + tail[1].unwrap(),
                statement: strip(statement).to_vec(),
                seg_text_start: seg_start,
            });
        }
        for (ti, target) in tails.iter().enumerate() {
            let body = &clean[target.seg_start..target.start];
            let mut label: Option<Text> = None;
            if !strip(body).is_empty() {
                let Some(existing) = plain.match_at(body, 0) else { continue };
                if !strip(&body[existing[1].unwrap()..]).is_empty() {
                    continue;
                }
                let gl = plain.names["label"];
                label = Some(body[existing[2 * gl].unwrap()..existing[2 * gl + 1].unwrap()].to_vec());
            }
            let jumpers: Vec<&Tail> = tails
                .iter()
                .enumerate()
                .filter(|(oi, other)| *oi != ti && norm(&other.statement) == norm(&target.statement) && !strip(&clean[other.seg_text_start..other.start]).is_empty())
                .map(|(_, o)| o)
                .collect();
            if jumpers.is_empty() {
                continue;
            }
            let fresh = match &label {
                Some(l) => st(l),
                None => fresh_label(source),
            };
            let line = (rfind_char(clean, '\n', target.start) + 1) as usize;
            let indent = &clean[line..target.start];
            let insert: Vec<(usize, usize, Text)> = if label.is_some() {
                vec![]
            } else {
                let pad = if strip(indent).is_empty() { st(indent) } else { " ".to_string() };
                vec![(target.start, target.start, cs(&format!("{fresh}:\n{pad}")))]
            };
            let child = |chosen: &[&Tail]| -> Text {
                let mut edits = insert.clone();
                for other in chosen {
                    edits.push((other.start, other.stop, cs(&format!("goto {fresh};"))));
                }
                edit(source, &edits)
            };
            for other in &jumpers {
                children.push(child(&[other]));
            }
            if jumpers.len() > 1 {
                children.push(child(&jumpers));
            }
        }
    }
    let mut result: Vec<Text> = vec![];
    for t in children {
        if t != source && !result.contains(&t) {
            result.push(t);
        }
        if result.len() >= LIMIT {
            break;
        }
    }
    result.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "switch_case_tail_goto.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
