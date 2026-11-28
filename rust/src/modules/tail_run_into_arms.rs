//! tail_run_into_arms.py: the plain statements between an `if`/`else` chain and the `break;` ending a case, written at the
//! end of each arm. Complete for every argument, except that `brace_pairs` handing back (`lo`/`hi` out of range) is `ni`.
use super::arm_block_support::{arm_chain, brace_pairs};
use super::csource::{rfind_char, splitlines_keep};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, rstrip, Edit};
use super::cs;
use crate::scan::py_isspace;
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "tail_run_into_arms";
const MAX_RUN: usize = 4;

fn strip(t: &[char]) -> &[char] { super::csource::strip(t) }

fn plain(text: &[char]) -> bool {
    let t = strip(text);
    t.last() == Some(&';') && !t.iter().any(|&c| c == '{' || c == '}')
        && re(r"^\s*(?:if|for|while|do|switch|return|break|continue|goto|case|default|else)\b").match_at(t, 0).is_none()
}

/// `variants(source, name)`: `None` when `brace_pairs` hands back to Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let by_close: HashMap<usize, usize> = pairs.iter().map(|&(o, c)| (c, o)).collect();
    // lines: (start, end-without-line-break, clean text)
    let mut lines: Vec<(usize, usize, &[char])> = vec![];
    let mut at = part.opening + 1;
    let body_end = part.end.min(source.len());
    for line in splitlines_keep(&source[(part.opening + 1).min(body_end)..body_end]) {
        let start = at;
        at += line.len();
        let mut n = line.len();
        while n > 0 && (line[n - 1] == '\r' || line[n - 1] == '\n') { n -= 1; }
        lines.push((start, start + n, &clean[start..(start + n).min(clean.len())]));
    }
    let exits = re(r"(?:return|goto|break|continue)\b[^;{}]*;\s*$");
    let ws = re(r"[ \t]*");
    let mut out: Vec<(Text, Text)> = vec![];
    for i in 0..lines.len() {
        if strip(lines[i].2) != ['b', 'r', 'e', 'a', 'k', ';'] { continue; }
        let mut j = i as isize - 1;
        while j >= 0 && i - (j as usize) <= MAX_RUN && plain(lines[j as usize].2) { j -= 1; }
        let run: Vec<usize> = ((j + 1) as usize..i).collect();
        if run.is_empty() || j < 0 || strip(lines[j as usize].2) != ['}'] { continue; }
        let lj = lines[j as usize];
        let closing = lj.0 + lj.2.iter().position(|&c| c == '}').unwrap();
        let Some(blocks) = arm_chain(clean, &by_close, closing) else { continue };
        if blocks.len() < 2 { continue; }
        for k in (1..=run.len()).rev() {
            let moved: Vec<Text> = run[..k].iter().map(|&r| strip(&source[lines[r].0..lines[r].1]).to_vec()).collect();
            let mut edits: Vec<Edit> = vec![];
            let mut ok = true;
            for &(a, b) in &blocks {
                let body = &clean[a + 1..b];
                if exits.search(rstrip(body), 0).is_some() { continue; }
                let ls = (rfind_char(clean, '\n', b) + 1) as usize;
                if !strip(&clean[ls..b]).is_empty() { ok = false; break; }
                let ind_end = ws.match_at(&source[ls..], 0).unwrap()[1].unwrap();
                let mut inner: Text = source[ls..ls + ind_end].to_vec();
                inner.extend(cs("    "));
                let mut rep: Text = vec![];
                for m in &moved { rep.extend_from_slice(&inner); rep.extend_from_slice(m); rep.push('\n'); }
                edits.push((ls, ls, rep));
            }
            if !ok || edits.is_empty() { continue; }
            for &r in &run[..k] {
                edits.push((lines[r].0, lines[r].1 + 1, vec![]));
            }
            let text = edit(source, &edits);
            if text != source && out.iter().all(|(_, t)| text != *t) {
                out.push((cs(FAMILY), text));
            }
        }
    }
    let _ = py_isspace;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_run_into_arms.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
