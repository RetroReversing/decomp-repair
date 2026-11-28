//! loop_exit_value_block.py: a search loop's "nothing found" value set once on the way out, not carried round the loop.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::escape;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "loop_exit_value_block";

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

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body();
    if re(r"\b(?:asm|__asm__|volatile)\b").search(body, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let (mut found, mut number) = (vec![], 0usize);
    let vars = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*0\s*;\s*while\b"));
    let variables: BTreeSet<Text> = vars.find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    for variable in variables {
        let x: String = escape(&variable).iter().collect();
        let v: String = variable.iter().collect();
        let read = re(&format!(r"(?<![\w.>]){x}\b"));
        let loop_re = re(&format!(
            r"((?<![\w.>]){x}\s*=\s*0\s*;\s*)while\s*\(([^{{}};]*)\)\s*\{{\s*{x}\s*=\s*([^;{{}}]+?)\s*;\s*if\s*\(([^{{}};]*)\)\s*break\s*;([^{{}}]*?){x}\s*=\s*0\s*;\s*\}}"
        ));
        let mut edits = vec![];
        for hit in finditer(&loop_re, clean, part.opening + 1, part.end) {
            let (cond, value, test, mid_c) = (group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 4), group(clean, &hit, 5));
            if read.search(cond, 0).is_some() || read.search(test, 0).is_some() || read.search(mid_c, 0).is_some() {
                continue;
            }
            number += 1;
            let label = format!("exit_value_{number}");
            let (ms, me) = span(&hit, 5);
            let mid: String = squash(slice(source, ms, me)).iter().collect();
            let mid = if mid.is_empty() { " ".to_string() } else { format!(" {mid} ") };
            let (c, va, t): (String, String, String) = (cond.iter().collect(), value.iter().collect(), test.iter().collect());
            let text = format!("while ({c}) {{ if ({t}) {{ {v} = {va}; goto {label}; }}{mid}}} {v} = 0; {label}:;");
            let (s, e) = span(&hit, 0);
            edits.push((s, e, text.chars().collect::<Text>()));
        }
        if !edits.is_empty() {
            found.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_exit_value_block.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
