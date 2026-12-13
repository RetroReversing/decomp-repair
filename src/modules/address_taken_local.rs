//! address_taken_local.py: `(void)&x;` before the single assignment of a scalar local, so it keeps its frame slot.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::local_weight_ladder::{declaration, units};
use super::pattern_repairs::{group, re, slice};
use super::{cs, escape};
use std::collections::HashSet;

const FAMILY: &str = "address_taken_local";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn scalars(source: &[char], name: &[char]) -> Vec<Text> {
    let mut found = vec![];
    let Some(part) = view(source, name) else { return found };
    for text in slice(&part.clean, part.opening + 1, part.end).split(|&c| c == '\n') {
        if let Some(m) = declaration(text) {
            let init: &[char] = if m[10].is_some() { group(text, &m, 5) } else { &[] };
            if !group(text, &m, 3).contains(&'*') && init.is_empty() && !text.contains(&'[') {
                found.push(group(text, &m, 4).to_vec());
            }
        }
    }
    found
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = slice(&part.clean, part.opening + 1, part.end);
    let (found, _) = units(source, name);
    let mut edits = vec![];
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: HashSet<Text> = HashSet::new();
    let mut add = |text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && seen.insert(text.clone()) {
            result.push((FAMILY.into(), text));
        }
    };
    for local in scalars(source, name) {
        let l = esc(&local);
        let mention = re(&format!(r"(?<![\w.>]){l}\b"));
        if re(&format!(r"(?&)\s*{l}\b")).search(body, 0).is_some() {
            continue;
        }
        if re(&format!(r"(?<![\w.>]){l}\s*(?:[-+*/%&|^]|<<|>>)=|(?:\+\+|--)\s*{l}\b|(?<![\w.>]){l}\s*(?:\+\+|--)")).search(body, 0).is_some() {
            continue;
        }
        let assignment = re(&format!(r"(?<![\w.>]){l}\s*=(?!=)"));
        let sets: Vec<_> = found
            .iter()
            .filter(|(_, _, text, counts)| counts.contains(&local) && assignment.match_at(strip(text), 0).is_some())
            .collect();
        if sets.len() != 1 || assignment.find_all(body).len() != 1 {
            continue;
        }
        if mention.find_all(body).len() < 4 {
            continue;
        }
        let (start, end, text, _) = sets[0];
        let line_start = source[..*start].iter().rposition(|&c| c == '\n').map(|p| p + 1).unwrap_or(0);
        let indent_len = source[line_start..*start].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        let indent = &source[line_start..line_start + indent_len];
        let mut rep = cs(&format!("(void)&{};\n", local.iter().collect::<String>()));
        rep.extend_from_slice(indent);
        rep.extend_from_slice(text);
        let change = (*start, *end, rep);
        edits.push(change.clone());
        add(edit(source, &[change]), &mut result);
        if result.len() >= LIMIT {
            return result;
        }
    }
    if edits.len() > 1 {
        add(edit(source, &edits), &mut result);
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_taken_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("address_taken_local.") => Some("ni".into()),
        _ => None,
    }
}
