//! late_load_store_hoist.py: a loaded value stored after a run of constant stores, moved up into the run.
//! Complete for every argument. Public: `variants`.
use super::csource::strip;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{group, re};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "late_load_store_hoist";
const LIMIT: usize = 24;
const PLACES: usize = 12;
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+(?:\.\d+)?f?)[uUlL]*";

pub(super) fn split_lines(t: &[char]) -> Vec<Text> { t.split(|&c| c == '\n').map(|x| x.to_vec()).collect() }

pub(super) fn squash(x: &[char]) -> Text { x.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() }

pub(super) fn is_cell(lhs: &[char]) -> bool {
    let l = strip(lhs);
    let s: String = l.iter().collect();
    s.contains("->") || s.starts_with('*') || s.starts_with("(*") || s.starts_with("( *") || s.starts_with("M2C_FIELD(")
}

fn calls(text: &[char]) -> bool {
    let cast = re(r"\(\s*(?:[su](?:8|16|32)|f32|char|short|int|long|void)\s*\**\s*\)");
    let mut out: Text = vec![];
    let mut at = 0;
    for m in cast.find_all(text) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.push(' ');
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    re(&format!(r"\b(?!(?:sizeof|M2C_FIELD)\b){IDENT}\s*\(")).search(&out, 0).is_some()
}

/// `_assignments(line)`: `[(lhs, rhs)]` of a line made only of plain assignments.
pub(super) fn assignments(line: &[char]) -> Option<Vec<(Text, Text)>> {
    let text = strip(line);
    if text.last() != Some(&';') || text.contains(&'{') || text.contains(&'}') || calls(text) { return None }
    let assign = re(r"^([^=;{}]+?)\s*=(?!=)\s*([^;{}]+)$");
    let tail = re(r"(?:[-+*/%&|^<>])$");
    let mut out = vec![];
    for piece in text[..text.len() - 1].split(|&c| c == ';') {
        let p = strip(piece);
        let m = assign.match_at(p, 0)?;
        if tail.search(group(p, &m, 1), 0).is_some() { return None }
        out.push((strip(group(p, &m, 1)).to_vec(), strip(group(p, &m, 2)).to_vec()));
    }
    Some(out)
}

pub(super) fn constant_store(line: &[char]) -> Option<Text> {
    let c = re(&format!(r"^([^=;{{}}]+?)\s*=\s*(?:\(\s*\w+\s*\**\)\s*)*{NUMBER}\s*;$"));
    let l = strip(line);
    let m = c.match_at(l, 0)?;
    if is_cell(group(l, &m, 1)) { Some(strip(group(l, &m, 1)).to_vec()) } else { None }
}

fn idents(x: &[char]) -> BTreeSet<Text> { re(IDENT).find_all(x).iter().map(|m| group(x, m, 0).to_vec()).collect() }

/// `_group(lines, at)`: `(first line, store target, texts read)`.
fn group_at(lines: &[Text], at: usize) -> Option<(usize, Text, Vec<Text>)> {
    let store = assignments(&lines[at])?;
    if store.len() != 1 || !is_cell(&store[0].0) || constant_store(&lines[at]).is_some() { return None }
    let (lhs, rhs) = store[0].clone();
    let mut first = at;
    let mut reads = vec![rhs.clone()];
    let mut needed = idents(&rhs);
    let local = re(&format!(r"^{IDENT}$"));
    while at - first < 2 && first > 0 {
        let Some(before) = assignments(&lines[first - 1]) else { break };
        if before.is_empty() || !before.iter().all(|(l, _)| local.search(l, 0).is_some()) { break }
        let lefts: BTreeSet<Text> = before.iter().map(|(l, _)| l.clone()).collect();
        if needed.intersection(&lefts).next().is_none() { break }
        first -= 1;
        for (_, right) in &before {
            reads.push(right.clone());
            needed.extend(idents(right));
        }
    }
    let memory = re(r"M2C_FIELD\(|->|\(\s*\*\s*\(|\*\s*\(\s*\(?\s*[A-Za-z_]\w*\s*\*");
    if !reads.iter().any(|x| memory.search(x, 0).is_some()) { return None }
    Some((first, lhs, reads))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = split_lines(&part.clean[part.opening..part.end]);
    let original = split_lines(&source[part.opening..part.end]);
    if body.len() != original.len() { return vec![] }
    let mut out = vec![];
    for at in 1..body.len() {
        let Some((first, lhs, reads)) = group_at(&body, at) else { continue };
        let joined: Text = reads.join(&' ');
        let read_text = squash(&joined);
        let mut places: Vec<usize> = vec![];
        let mut head = first as isize - 1;
        while head >= 0 {
            let Some(cell) = constant_store(&body[head as usize]) else { break };
            let sq = squash(&cell);
            if sq == squash(&lhs) || super::pattern_repairs::find_text(&read_text, &sq, 0).is_some() { break }
            places.push(head as usize);
            head -= 1;
        }
        if places.len() < 2 { continue }
        for &place in places.iter().rev().take(PLACES) {
            let mut moved: Vec<&Text> = vec![];
            moved.extend(&original[..place]);
            moved.extend(&original[first..at + 1]);
            moved.extend(&original[place..first]);
            moved.extend(&original[at + 1..]);
            let mut child: Text = source[..part.opening].to_vec();
            for (i, l) in moved.iter().enumerate() {
                if i > 0 { child.push('\n') }
                child.extend_from_slice(l);
            }
            child.extend_from_slice(&source[part.end..]);
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT { return out }
        }
    }
    let _ = escape;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "late_load_store_hoist.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
