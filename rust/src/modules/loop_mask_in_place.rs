//! loop_mask_in_place.py: a value masked in a loop's test every pass, masked in place before the loop.
//! Complete for every argument.
use super::cs;
use super::hoisted_invariant_inline::loops;
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, slice, Edit};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "loop_mask_in_place";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `pattern.search(text, pos, endpos)`.
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    if pos > t.len() {
        return None;
    }
    r.search_from(t, pos, false)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let lps = loops(clean, part.opening + 1, part.end - 1);
    let masked = re(&format!(r"(?:!=|==)\s*(\(\s*({IDENT})\s*&\s*({NUMBER})\s*\))"));
    let head_re = re(r"(?:\bfor\s*\([^(){}]*\)|\bwhile\s*\([^{};]*\)|\bdo)\s*\Z");
    let setup_re = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)[^;{{}}]*;\s*\Z"));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&masked, clean, part.opening, part.end) {
        let value = group(clean, &hit, 2).to_vec();
        let vs = st(&value);
        let hs = hit[0].unwrap();
        let inside: Vec<(usize, usize)> = lps.iter().copied().filter(|&(b, e)| b < hs && hs < e).collect();
        if inside.is_empty() {
            continue;
        }
        let brace = inside.iter().max().unwrap().0;
        let Some(head) = search_in(&head_re, clean, part.opening, brace) else { continue };
        if re(&format!(r"\b{INTEGER}\s+{vs}\s*;")).search(body, 0).is_none() || address_taken(body, &value) {
            continue;
        }
        let start = head[0].unwrap();
        let mut sets: Vec<usize> = vec![];
        for m in re(&format!(r"(?<=[;{{}}])\s*{vs}\s*=(?!=)[^;{{}}]*;")).find_all(&clean[..start]) {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            if a < part.opening {
                continue;
            }
            let whole = &clean[a..b];
            let eq = whole.iter().position(|&c| c == '=').unwrap();
            if !st(&whole[eq + 1..]).contains(&vs) {
                sets.push(a);
            }
        }
        if sets.is_empty() || re(&format!(r"\b{vs}\b")).find_all(body).len() != sets.len() + 2 {
            continue;
        }
        let mut setup = start;
        while let Some(before) = search_in(&setup_re, clean, part.opening, setup) {
            if group(clean, &before, 1) == &value[..] {
                break;
            }
            setup = before[0].unwrap();
        }
        let mut places = vec![start];
        if setup != start {
            let seg = &clean[setup..start];
            places.insert(0, setup + seg.len() - lstrip(seg).len());
        }
        let last = *sets.last().unwrap();
        for place in places {
            if place <= last {
                continue;
            }
            let ls = source[..place].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let line = &source[ls..place];
            let indent: Text = if line.iter().all(|&c| crate::scan::py_isspace(c)) { line.to_vec() } else { vec![] };
            let mut ins = cs(&format!("{} &= ", vs));
            ins.extend_from_slice(group(clean, &hit, 3));
            ins.extend(cs(";\n"));
            ins.extend(indent);
            let edits: Vec<Edit> = vec![(place, place, ins), (hit[2].unwrap(), hit[3].unwrap(), value.clone())];
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_mask_in_place.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
