//! repeated_run_scopes.py: each copy of a repeated statement run wrapped in its own one-shot `do { } while (0)`.
use super::arm_block_support::{brace_pairs, statements};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, re_m, slice};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "repeated_run_scopes";
const LIMIT: usize = 6;

/// `' '.join(text.split())`.
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    for word in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(word);
    }
    out
}

/// `variants(source, name)`. `None`: the brace or statement scan declines (Python wraps or raises there).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let hi = if clean.get(part.end) == Some(&'}') { part.end + 1 } else { part.end };
    let found = brace_pairs(clean, part.opening as isize, hi as isize)?;
    let mut pairs: Vec<(usize, usize)> = found.unwrap_or_default();
    if pairs.is_empty() {
        pairs = vec![(part.opening, part.end)];
    }
    pairs.sort();
    let call = re(r"(?<![\w.])(?!(?:if|while|for|switch|sizeof|return)\b)[A-Za-z_]\w*\s*\(");
    let unsafe_re = re_m(r"\b(?:break|continue|case|default)\b|^[ \t]*#");
    let declaration = re(r"(?!(?:return|goto|else|do)\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)\**\s*[A-Za-z_]\w*\s*(?:[;=,\[]|$)");
    let (mut out, mut seen): (Vec<(String, Text)>, HashSet<Text>) = (vec![], HashSet::new());
    for (opening, closing) in pairs {
        let spans = statements(clean, opening as isize + 1, closing as isize)?;
        let texts: Vec<Text> = spans.iter().map(|&(a, b)| squash(slice(clean, a, b))).collect();
        let mut anchors: Vec<&Text> = vec![];
        for t in &texts {
            if !anchors.contains(&t) {
                anchors.push(t);
            }
        }
        for anchor in anchors {
            let starts: Vec<usize> = (0..texts.len()).filter(|&i| &texts[i] == anchor).collect();
            if starts.len() < 2 || anchor.contains(&'{') || call.search(anchor, 0).is_none() {
                continue;
            }
            let mut ends: Vec<usize> = starts[1..].to_vec();
            ends.push(spans.len());
            let runs: Vec<(usize, usize)> = starts.iter().copied().zip(ends).collect();
            let bad = runs.iter().any(|&(a, b)| {
                unsafe_re.search(slice(clean, spans[a].0, spans[b - 1].1), 0).is_some()
                    || texts[a..b].iter().any(|t| declaration.match_at(t, 0).is_some())
            });
            if bad {
                continue;
            }
            let edits: Vec<_> = runs
                .iter()
                .map(|&(a, b)| {
                    let (begin, end) = (spans[a].0, spans[b - 1].1);
                    let mut t: Text = "do {\n".chars().collect();
                    t.extend_from_slice(slice(source, begin, end));
                    t.extend("\n} while (0);".chars());
                    (begin, end, t)
                })
                .collect();
            let text = edit(source, &edits);
            if seen.insert(text.clone()) {
                out.push((FAMILY.to_string(), text));
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_run_scopes.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
