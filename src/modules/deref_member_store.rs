//! deref_member_store.py: a store through a pointer variable, `*p = v;`, written as a member of a one-member record.
//! Complete for every argument.
use super::integer_repair_support::{edit, view, IDENT, INTEGER};
use super::line_scan::lines;
use super::pattern_repairs::{finditer, find_text, re, re_m, Edit};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "deref_member_store";
const LIMIT: usize = 8;
const NEAR: usize = 6;
const WIDTH: &str = r"(?:[su](?:8|16|32)|char|short|int|unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int))";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_norm(type_)`: runs of whitespace as one space.
fn norm(t: &[char]) -> Text {
    let mut out = vec![];
    let mut space = false;
    for &c in t {
        if py_isspace(c) {
            if !space {
                out.push(' ');
            }
            space = true;
        } else {
            out.push(c);
            space = false;
        }
    }
    out
}

fn record(t: &[char]) -> Text {
    let n: Text = norm(t).iter().map(|&c| if c == ' ' { '_' } else { c }).collect();
    cat(&[&cs("__repair_deref_"), &n])
}

fn set<T: PartialEq>(v: &mut Vec<(Text, T)>, key: Text, value: T) {
    match v.iter_mut().find(|(k, _)| *k == key) {
        Some((_, x)) => *x = value,
        None => v.push((key, value)),
    }
}

/// `_build(source, start, stores)`: the source with the chosen `(offset, end, pointer, type)` stores as members.
fn build(source: &[char], start: usize, stores: &[(usize, usize, Text, Text)]) -> Text {
    let mut edits: Vec<Edit> = vec![];
    let mut kinds: Vec<Text> = vec![];
    for (at, end, pointer, ty) in stores {
        edits.push((*at, *end, cat(&[&cs("((("), &record(ty), &cs(" *) "), pointer, &cs(")->value)")])));
        let k = norm(ty);
        if !kinds.contains(&k) {
            kinds.push(k);
        }
    }
    kinds.sort();
    let mut typedefs: Text = vec![];
    for t in &kinds {
        let tail = cat(&[&cs("} "), &record(t), &cs(";")]);
        if find_text(&source[..start], &tail, 0).is_none() {
            typedefs.extend(cat(&[&cs("\ntypedef struct { "), t, &cs(" value; } "), &record(t), &cs(";")]));
        }
    }
    let shifted: Vec<Edit> = edits.into_iter().map(|(s, e, r)| (s + typedefs.len(), e + typedefs.len(), r)).collect();
    edit(&cat(&[&source[..start], &typedefs, &source[start..]]), &shifted)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() || find_text(&part.clean, &cs("__repair_deref_"), 0).is_some() {
        return vec![];
    }
    let cut = |c: char| part.clean[..part.opening.min(part.clean.len())].iter().rposition(|&x| x == c).map_or(-1, |p| p as isize);
    let start = (cut(';').max(cut('}')) + 1) as usize;
    let head = &part.clean[..start];
    let mut pointers: Vec<(Text, Text)> = vec![];
    for m in re_m(&format!(r"^[ \t]*extern\s+({WIDTH})\s*\*\s*({IDENT})\s*;[ \t]*$")).find_all(head) {
        set(&mut pointers, head[m[4].unwrap()..m[5].unwrap()].to_vec(), norm(&head[m[2].unwrap()..m[3].unwrap()]));
    }
    let mut scalars: Vec<Text> = vec![];
    for m in re_m(&format!(r"^[ \t]*extern\s+({INTEGER})\s+({IDENT})\s*;[ \t]*$")).find_all(head) {
        let n = head[m[4].unwrap()..m[5].unwrap()].to_vec();
        if !scalars.contains(&n) {
            scalars.push(n);
        }
    }
    let local_re = re(&format!(r"(?<![\w*])({WIDTH})\s*\*\s*({IDENT})\s*;"));
    for local in finditer(&local_re, &part.clean, part.opening, part.end) {
        let lname = &part.clean[local[4].unwrap()..local[5].unwrap()];
        let used = rx(&[&cs(r"(?<![\w.>])"), &escape(lname), &cs(r"\b\s*[;=,\[]")], 0);
        if !used.find_all(part.body()).is_empty() {
            set(&mut pointers, lname.to_vec(), norm(&part.clean[local[2].unwrap()..local[3].unwrap()]));
        }
    }
    if pointers.is_empty() || scalars.is_empty() {
        return vec![];
    }
    scalars.sort();
    let alt: Text = scalars.iter().map(|s| escape(s)).collect::<Vec<_>>().join(&'|');
    let read = rx(&[&cs(r"(?<![\w.>])(?:"), &alt, &cs(r")\b(?!\s*\()")], 0);
    let stop = re(r"\bgoto\b|\breturn\b|\bbreak\b|[{}]");
    let width_full = re(&format!(r"(?:{WIDTH})\Z"));
    let lhs_re = re(&format!(r"(?:(?<=[;{{}})])|^)\s*(\*\s*({IDENT}))\s*=(?!=)"));
    let body = lines(&part, source);
    let mut found: Vec<(usize, usize, Text, Text)> = vec![];
    for (index, line) in body.iter().enumerate() {
        for hit in lhs_re.find_all(&line.text) {
            let pointer = line.text[hit[4].unwrap()..hit[5].unwrap()].to_vec();
            let Some((_, ty)) = pointers.iter().find(|(k, _)| *k == pointer) else { continue };
            if width_full.match_at(&pointer, 0).is_some() {
                continue;
            }
            let window = &body[(index + 1).min(body.len())..(index + 1 + NEAR).min(body.len())];
            let Some(reads) = window.iter().position(|w| read.search(&w.text, 0).is_some()) else { continue };
            if window[..reads].iter().any(|w| stop.search(&w.text, 0).is_some()) {
                continue;
            }
            found.push((line.start + hit[2].unwrap(), line.start + hit[3].unwrap(), pointer, ty.clone()));
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let mut results: Vec<(String, Text)> = vec![];
    let mut children: Vec<Vec<(usize, usize, Text, Text)>> = vec![];
    if found.len() > 1 {
        children.push(found.clone());
    }
    for one in &found {
        children.push(vec![one.clone()]);
    }
    for chosen in &children {
        let text = build(source, start, chosen);
        if !text.is_empty() && text != source && !results.iter().any(|(_, t)| *t == text) {
            results.push((FAMILY.to_string(), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deref_member_store.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
