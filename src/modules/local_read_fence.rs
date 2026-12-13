//! local_read_fence.py: a pointer local's one read in a statement taken through a fenced scratch copy.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view};
use super::local_weight_ladder::{declaration, units_counted};
use super::pattern_repairs::{group, re, slice};
use super::{cs, escape};
use std::collections::{BTreeMap, HashSet};

const FAMILY: &str = "local_read_fence";
const LIMIT: usize = 60;
const DEPTHS: [usize; 2] = [1, 2];

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn pointers(source: &[char], name: &[char]) -> BTreeMap<Text, Text> {
    let mut found = BTreeMap::new();
    let Some(part) = view(source, name) else { return found };
    for text in slice(&part.clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        if let Some(m) = declaration(text) {
            let init: &[char] = if m[10].is_some() { group(text, &m, 5) } else { &[] };
            let gap = group(text, &m, 3);
            if gap.contains(&'*') && init.is_empty() {
                let stars = gap.iter().filter(|&&c| c == '*').count();
                found.insert(group(text, &m, 4).to_vec(), cs(&format!("{} {}", st(group(text, &m, 2)), "*".repeat(stars))));
            }
        }
    }
    found
}

fn fenced(text: &[char], local: &[char], declared: &[char], depth: usize) -> Option<Text> {
    let scratch = format!("__fence_{}", st(local));
    let clean = blank(text);
    let name = esc(local);
    let wrapped = format!(r"(?:\(\s*)*{name}\b(?:\s*\))*");
    let bad = format!(
        r"(?&)\s*(?:\(\s*)*{name}\b|(?:\+\+|--)\s*{wrapped}|(?<![\w.>]){wrapped}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))"
    );
    if re(&bad).search(&clean, 0).is_some() {
        return None;
    }
    let read = re(&format!(r"(?<![\w.>]){name}\b(?!\s*(?:[-+*/%&|^]|<<|>>)?=(?!=))"));
    if read.find_all(text).len() != 1 {
        return None;
    }
    let stripped = strip(text);
    let m = read.search(stripped, 0)?;
    let mut body: Text = stripped[..m[0].unwrap()].to_vec();
    body.extend(cs(&scratch));
    body.extend_from_slice(&stripped[m[1].unwrap()..]);
    let fence = format!("{}{scratch} = {};{}", "do { ".repeat(depth), st(local), " } while (0);".repeat(depth));
    Some(cs(&format!("{{ {}{scratch}; {fence} {} }}", st(declared), st(&body))))
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let ptrs = pointers(source, name);
    if ptrs.is_empty() {
        return vec![];
    }
    let (found, _) = units_counted(source, name);
    let Some(part) = view(source, name) else { return vec![] };
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut add = |text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && seen.insert(text.clone()) {
            result.push((FAMILY.into(), text));
        }
    };
    let cleaned = blank(source);
    for (local, declared) in &ptrs {
        let l = esc(local);
        if re(&format!(r"\b__fence_{l}\b")).search(&cleaned, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?&)\s*(?:\(\s*)*{l}\b")).search(part.body(), 0).is_some() {
            continue;
        }
        let reads: Vec<_> = found.iter().filter(|u| u.3.get(local) == Some(&1)).collect();
        for depth in DEPTHS {
            let mut edits = vec![];
            for (start, end, text, _) in &reads {
                let Some(f) = fenced(text, local, declared, depth) else { continue };
                edits.push((*start, *end, f.clone()));
                add(edit(source, &[(*start, *end, f)]), &mut result);
            }
            if edits.len() > 1 {
                add(edit(source, &edits), &mut result);
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_read_fence.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("local_read_fence.") => Some("ni".into()),
        _ => None,
    }
}
