//! arm_global_store_pointer.py: a global a switch arm stores to after a call, written through a pointer the arm takes at
//! its start. Complete for every argument.
use super::csource::{blank, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "arm_global_store_pointer";
const LIMIT: usize = 8;
const POINTER: &str = "ptr";

fn arms(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize)> {
    let label = re(r"(?:case\b[^:;{}]*|default\s*):(?!:)");
    let word = re(r"\w");
    let mut labels: Vec<(usize, usize)> = vec![];
    let (mut depth, mut at): (i64, usize) = (0, opening + 1);
    while at + 1 < end {
        let c = clean[at];
        if c == '{' || c == '(' {
            depth += 1;
        } else if c == '}' || c == ')' {
            depth -= 1;
        } else if depth == 0 && word.match_at(&clean[at - 1..at], 0).is_none() {
            if let Some(hit) = label.match_at(slice(clean, at, end), 0) {
                let e = hit[1].unwrap();
                labels.push((at, at + e));
                at += e;
                continue;
            }
        }
        at += 1;
    }
    (0..labels.len()).map(|n| (labels[n].1, if n + 1 < labels.len() { labels[n + 1].0 } else { end - 1 })).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let outside = blank(&source[..part.opening]);
    let mut globals_: BTreeMap<Text, Text> = BTreeMap::new();
    let ext = re_m(&format!(r"^\s*extern\s+((?:(?:unsigned|signed|volatile)\s+)*{IDENT})\s+({IDENT})\s*;"));
    for m in finditer(&ext, &outside, 0, outside.len()) {
        globals_.insert(grp(&outside, &m, 2).unwrap().to_vec(), strip(grp(&outside, &m, 1).unwrap()).to_vec());
    }
    let region = slice(clean, part.opening, part.end);
    let store_re = re(&format!(r"(?:(?<=[;{{}}])|^)\s*({IDENT})\s*=(?!=)\s*([^;]*);"));
    let final_re = re(r"\bbreak\s*;(?=\s*$)");
    let case_re = re(r"\b(?:case|default)\b");
    let ptr_re = re(&format!(r"\b{POINTER}\b"));
    let call_re = re(&format!(r"\b(?!if\b|while\b|for\b|switch\b|return\b|sizeof\b){IDENT}\s*\("));
    let mut sites: Vec<(usize, usize, usize, usize, Text, Text)> = vec![];
    for switch in finditer(&re(r"\bswitch\s*\("), region, 0, region.len()) {
        let paren = part.opening + switch[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        if after == 0 {
            continue;
        }
        let Some(brace) = re(r"\s*\{").match_at(&clean[after.min(clean.len())..], 0) else { continue };
        let opening = after + brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        for (start, stop) in arms(clean, opening, end) {
            let text = slice(clean, start, stop);
            let Some(fin) = final_re.search(text, 0) else { continue };
            if case_re.search(text, 0).is_some() || ptr_re.search(text, 0).is_some() {
                continue;
            }
            for store in finditer(&store_re, text, 0, text.len()) {
                let symbol = grp(text, &store, 1).unwrap();
                match globals_.get(symbol) {
                    Some(g) if !g.contains(&'*') => {}
                    _ => continue,
                }
                let before = &text[..store[2].unwrap()];
                if call_re.search(before, 0).is_none() {
                    continue;
                }
                let sy: String = escape(symbol).iter().collect();
                if re(&format!(r"\b{sy}\s*=(?!=)")).search(before, 0).is_some() {
                    continue;
                }
                sites.push((
                    start,
                    start + fin[1].unwrap(),
                    start + store[2].unwrap(),
                    start + store[1].unwrap(),
                    symbol.to_vec(),
                    strip(grp(text, &store, 2).unwrap()).to_vec(),
                ));
                break;
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let volatile = re(r"\bvolatile\s+");
    let apply = |chosen: &[(usize, usize, usize, usize, Text, Text)]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for (arm_start, arm_end, store_start, store_end, symbol, value) in chosen {
            let kind: String = sub(&volatile, &globals_[symbol], &[]).iter().collect();
            let sy: String = symbol.iter().collect();
            edits.push((*arm_start, *arm_start, cs(&format!("\n      {{\n        {kind} *{POINTER} = &{sy};"))));
            edits.push((*store_start, *store_end, cs(&format!("*{POINTER} = {};", value.iter().collect::<String>()))));
            edits.push((*arm_end, *arm_end, cs("\n      }")));
        }
        edit(source, &edits)
    };
    let mut results = vec![(FAMILY.to_string(), apply(&sites))];
    if sites.len() > 1 {
        for site in sites.iter().take(LIMIT) {
            results.push((FAMILY.to_string(), apply(std::slice::from_ref(site))));
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_global_store_pointer.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
