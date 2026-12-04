//! fence_break_unwrap.py: a `break` that m2c put inside a `do { } while (0);` fence, meant for the `switch` around it.
use super::cs;
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines, loops, Line};
use super::pattern_repairs::{re, Edit};
use std::collections::BTreeMap;

const FAMILY: &str = "fence_break_unwrap";
/// `LIMIT`.
pub const LIMIT: usize = 6;

type Loop = (usize, usize, usize, usize);

fn is_fence(body: &[Line], l: &Loop) -> bool {
    re(r"(?:while\s*\(\s*0\s*\)\s*;)\Z").match_at(body[l.3].stripped(), 0).is_some()
}

fn has_own_break(body: &[Line], opening: usize, closing: usize) -> bool {
    let openers = re(r"(?:do|for|while|switch)\b");
    let mut index = opening + 1;
    while index < closing {
        let text = body[index].stripped();
        if openers.match_at(text, 0).is_some() {
            let nxt = index + 1;
            let inner = if nxt < closing && body[nxt].stripped() == ['{'] { block_end(body, nxt) } else { None };
            let Some(inner) = inner else {
                index += 1;
                continue;
            };
            index = inner + 1;
            if text.starts_with(&cs("do")) && index < closing && body[index].stripped().starts_with(&cs("while")) {
                index += 1;
            }
            continue;
        }
        if text == cs("break;").as_slice() {
            return true;
        }
        index += 1;
    }
    false
}

fn only_child(outer: &Loop, inner: &Loop) -> bool {
    outer.1 + 1 == inner.0 && inner.3 + 1 == outer.2
}

/// `variants(source, name)`: each fence holding its own `break;` unwrapped with the fences around it that hold nothing else.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = lines(&part, source);
    let fences: Vec<Loop> = loops(&body).into_iter().filter(|l| is_fence(&body, l)).collect();
    let mut chains: Vec<Vec<Loop>> = vec![];
    for l in &fences {
        if !has_own_break(&body, l.1, l.2) {
            continue;
        }
        let mut chain = vec![*l];
        loop {
            let last = *chain.last().unwrap();
            let parent = fences.iter().find(|p| p.0 < last.0 && last.3 < p.3 && only_child(p, &last));
            match parent {
                Some(p) => chain.push(*p),
                None => break,
            }
        }
        chains.push(chain);
    }
    let edits = |chain: &[Loop]| -> Vec<Edit> {
        let mut found = vec![];
        for l in chain {
            for index in [l.0, l.1, l.2, l.3] {
                found.push((body[index].start, body[index].end, vec![]));
            }
        }
        found
    };
    let mut out: Vec<Vec<char>> = vec![];
    for chain in chains.iter().take(LIMIT) {
        let child = apply(source, &edits(chain));
        if child != source && !out.contains(&child) {
            out.push(child);
        }
    }
    if chains.len() > 1 {
        let mut every: BTreeMap<(usize, usize), Edit> = BTreeMap::new();
        for chain in &chains {
            for e in edits(chain) {
                every.insert((e.0, e.1), e);
            }
        }
        let child = apply(source, &every.into_values().collect::<Vec<_>>());
        if !out.contains(&child) {
            out.push(child);
        }
    }
    out.into_iter().map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_break_unwrap.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
