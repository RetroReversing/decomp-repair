//! update_run_scope.py: a run of scalar updates at a loop body's end, wrapped in one-shot `do { } while (0)` scopes.
//! `variants(source, name)`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "update_run_scope";
const LIMIT: usize = 12;

/// `_updates(part, names)`: `(start, end, variable, plain_step)` of each update statement of a plain local.
fn updates(part: &View, names: &BTreeSet<Text>) -> Vec<(usize, usize, Text, bool)> {
    let update = re(&format!(
        r"\s*(?:\+\+({IDENT})|({IDENT})\s*(?:\+\+|--)|({IDENT})\s*[-+]=\s*({NUMBER}|{IDENT}))\s*;"
    ));
    let mut found = vec![];
    let limit = part.end.saturating_sub(1).min(part.clean.len());
    // `(?<=[;{}])` over clean[:end - 1]: every position just after a `;`, `{` or `}`
    for p in 1..=limit {
        if !matches!(part.clean[p - 1], ';' | '{' | '}') || p <= part.opening {
            continue;
        }
        let Some(m) = update.match_at(&part.clean, p) else { continue };
        let var = [1, 2, 3].iter().find_map(|&k| m[2 * k].map(|_| group(&part.clean, &m, k).to_vec())).unwrap();
        if !names.contains(&var) {
            continue;
        }
        let plain = m[6].is_none() || group(&part.clean, &m, 4) == ['1'];
        found.push((p, m[1].unwrap(), var, plain));
    }
    found
}

/// `_locals(part)`: scalars and pointers the function declares (a parameter too), whose address it never takes.
fn locals(part: &View) -> BTreeSet<Text> {
    let head = slice(&part.clean, 0, part.opening);
    let at = head.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    let params = &head[at..];
    let decl = re(&format!(r"\b(?:{INTEGER}|void)\b\s*((?:\*\s*)*)({IDENT})\s*(?=[;=,)])"));
    let mut names = BTreeSet::new();
    for text in [params, part.body()] {
        for m in finditer(&decl, text, 0, text.len()) {
            names.insert(group(text, &m, 2).to_vec());
        }
    }
    names
        .into_iter()
        .filter(|n| {
            let p: String = n.iter().collect();
            re(&format!(r"(?&)\s*{p}\b")).search(part.body(), 0).is_none()
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let marker = cs("__repair_update_run");
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some()
        || (0..source.len()).any(|i| source[i..].starts_with(&marker))
    {
        return vec![];
    }
    let names = locals(&part);
    let updates = updates(&part, &names);
    let mut runs: Vec<(usize, usize, usize)> = vec![];
    for i in 0..updates.len() {
        for length in [3usize, 2, 1] {
            let run = &updates[i..(i + length).min(updates.len())];
            if run.len() < length {
                continue;
            }
            if run.windows(2).any(|w| slice(&part.clean, w[0].1, w[1].0).iter().any(|&c| !py_isspace(c))) {
                continue;
            }
            let vars: BTreeSet<&Text> = run.iter().map(|u| &u.2).collect();
            if vars.len() < length {
                continue;
            }
            if length == 1 && run[0].3 {
                continue;
            }
            let (start, end) = (run[0].0, run[run.len() - 1].1);
            if re(r"\s*}").match_at(slice_from(&part.clean, end), 0).is_none() {
                continue;
            }
            runs.push((length, start, end));
        }
    }
    runs.sort_by_key(|&(length, start, _)| (std::cmp::Reverse(length), start));
    let mut out = vec![];
    for (_, start, end) in runs {
        let seg = slice(source, start, end);
        let text = strip(seg);
        let lead = &seg[..seg.len() - super::pattern_repairs::lstrip(seg).len()];
        for depth in 1..=3usize {
            let mut wrapped = lead.to_vec();
            wrapped.extend(cs("/*__repair_update_run*/"));
            for _ in 0..depth {
                wrapped.extend(cs("do { "));
            }
            wrapped.extend_from_slice(text);
            for _ in 0..depth {
                wrapped.extend(cs(" } while (0);"));
            }
            out.push((cs(FAMILY), edit(source, &[(start, end, wrapped)])));
        }
    }
    out.truncate(LIMIT);
    let _ = span;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "update_run_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
