//! loop_tail_update_order_repairs.py: the order of a loop's last two counter updates.
use super::integer_repair_support::{edit, view, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{finditer, group, re, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const LIMIT: usize = 24;

fn step() -> String {
    format!(r"(?:{IDENT}\s*(?:[+-]=\s*(?:0[xX][0-9A-Fa-f]+|\d+)|\+\+|--)|(?:\+\+|--)\s*{IDENT})\s*;")
}
fn step_expr() -> String {
    format!(r"(?:{IDENT}\s*(?:[+-]=\s*(?:0[xX][0-9A-Fa-f]+|\d+)|\+\+|--)|(?:\+\+|--)\s*{IDENT})")
}

/// `_target(text)`: the first identifier in `text`.
fn target(text: &[char]) -> Text {
    let m = re(IDENT).search(text, 0).expect("a step names a variable");
    text[m[0].unwrap()..m[1].unwrap()].to_vec()
}

/// `variants(source, name, header='')`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let st = step();
    let tail = re(&format!(r"(\s*)({st})(\s*)({st})(\s*)\}}\s*while\s*\("));
    let adjacent = re(&format!(r"(?<=[;{{}}])(\s*)({st})(\s*)({st})"));
    let se = step_expr();
    let for_steps = re(&format!(r"\bfor\s*\([^;()]*;[^;]*;\s*({se})(\s*,\s*)({se})\s*\)"));
    let do_head = re(r"do\s*\{");
    let mut swaps: Vec<Vec<Option<usize>>> = vec![];
    for (start, end) in loops_of(clean, part.opening, part.end) {
        if do_head.match_at(&clean[start..end], 0).is_none() {
            continue;
        }
        for m in finditer(&tail, clean, start, end) {
            if target(group(clean, &m, 2)) != target(group(clean, &m, 4)) {
                swaps.push(m);
            }
        }
    }
    let mut singles: Vec<(usize, usize, Text)> = vec![];
    for m in &swaps {
        let (first, second) = (span(m, 2), span(m, 4));
        let mut t = source[second.0..second.1].to_vec();
        t.extend_from_slice(&source[first.1..second.0]);
        t.extend_from_slice(&source[first.0..first.1]);
        singles.push((first.0, second.1, t));
    }
    let mut out: Vec<Text> = singles.iter().map(|e| edit(source, &[e.clone()])).collect();
    if singles.len() > 1 {
        out.push(edit(source, &singles));
    }
    let mut done: BTreeSet<usize> = swaps.iter().map(|m| span(m, 2).0).collect();
    for (pattern, a, b) in [(&adjacent, 2, 4), (&for_steps, 1, 3)] {
        for m in finditer(pattern, clean, part.opening, part.end) {
            let (sa, sb) = (span(&m, a), span(&m, b));
            if done.contains(&sa.0) || target(group(clean, &m, a)) == target(group(clean, &m, b)) {
                continue;
            }
            done.insert(sa.0);
            let mut t = source[sb.0..sb.1].to_vec();
            t.extend_from_slice(&source[sa.1..sb.0]);
            t.extend_from_slice(&source[sa.0..sa.1]);
            out.push(edit(source, &[(sa.0, sb.1, t)]));
        }
    }
    out.into_iter().take(LIMIT).filter(|c| c.as_slice() != source).map(|c| (cs("loop_tail_update_order"), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_tail_update_order_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
