//! load_above_global_store.py: a pointer loaded by the statement after a global store, loaded before the store.
//! Complete for every argument.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, span, sub};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "load_above_global_store";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `_statement_end(clean, at)`: past the first top-level `;`, `None` when a bracket closes first or none is found.
fn statement_end(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for position in at..clean.len() {
        let c = clean[position];
        depth += "([{".contains(c) as i64;
        depth -= ")]}".contains(c) as i64;
        if c == ';' && depth == 0 {
            return Some(position + 1);
        }
        if depth < 0 {
            return None;
        }
    }
    None
}

fn replace_all(text: &[char], needle: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(needle) {
            out.extend_from_slice(with);
            i += needle.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let head = slice(source, 0, part.opening);
    let mut names: Vec<Text> = vec![];
    for m in re_m(&format!(r"(?m)^\s*extern\s+[^;(]*?\b({ID})\s*(?:\[[^\]]*\])?\s*;")).find_all(head) {
        names.push(grp(head, &m, 1).unwrap().to_vec());
    }
    if names.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let store_re = re_m(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<global>{ID})\s*(?:[|&^+-]?=)(?!=)[^;\n]*;[ \t]*\n"));
    let inline_call = re(r"\binline_fn\d*\s*\(");
    let call = re(&format!(r"\b{ID}\s*\("));
    let keyword = re(r"\s*(?:if|while|for|do|switch|return|goto|else|case|default)\b");
    let ty = r"((?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*)\s*\*\s*\*";
    let load_re = re(&format!(
        r"\*\s*\(\s*\(\s*{ty}\s*\)\s*(?:\(\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<a>{ID})\s*\)\s*\+\s*{NUM}\s*\)|inline_fn\d*\s*\(\s*\(\s*char\s*\*\s*\)\s*(?P<b>{ID})\s*,\s*{NUM}\s*\))\s*\)"
    ));
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, item: (Text, Text)| {
        if !out.contains(&item) {
            out.push(item);
        }
    };
    let mut used = 0usize;
    for store in finditer(&store_re, clean, part.opening + 1, part.end) {
        let global = grp(clean, &store, 2).unwrap();
        let (ss, se) = span(&store, 0);
        let whole = slice(clean, ss, se);
        if !names.iter().any(|n| n == global) || call.search(&sub(&inline_call, &cs("("), whole, 0), 0).is_some() {
            continue;
        }
        let Some(end) = statement_end(clean, se).filter(|&e| e != 0) else { continue };
        if keyword.match_at(clean, se).is_some() {
            continue;
        }
        let mut seen: Vec<Text> = vec![];
        for load in finditer(&load_re, clean, se, end) {
            let (ls, le) = span(&load, 0);
            let text = clean[ls..le].to_vec();
            let base = grp(clean, &load, 2).filter(|g| !g.is_empty()).or_else(|| grp(clean, &load, 3)).unwrap();
            if seen.contains(&text) || re(&format!(r"\b{}\b", st(base))).search(whole, 0).is_some() {
                continue;
            }
            seen.push(text);
            let local = format!("held{used}");
            let words: Vec<&[char]> = grp(clean, &load, 1).unwrap().split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
            let kind = format!("{} *", st(&words.join(&' ')));
            used += 1;
            let body = &source[se..end];
            let loaded = &source[ls..le];
            let indent = st(grp(clean, &store, 1).unwrap());
            let edits: Vec<Edit> = vec![
                (ss, ss, cs(&format!("{indent}{local} = {};\n", st(loaded)))),
                (se, end, replace_all(body, loaded, &cs(&local))),
                (part.opening + 1, part.opening + 1, cs(&format!("\n  {kind}{local};"))),
            ];
            push(&mut out, (cs(FAMILY), edit(source, &edits)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_above_global_store.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
