//! permuter_local.py: `variants(source, name)`, cheap local ordering hypotheses (adjacent constant stores through one
//! pointer, a word store spelled through a single-member view, the multiply-by-33 operand order).
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, py_int, rstrip, slice, slice_from, span};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

type Text = Vec<char>;

fn grp(t: &[char], m: &[Option<usize>], k: usize) -> Text {
    let (a, b) = span(m, k);
    t[a..b].to_vec()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`; `None` where a number is too large to reproduce.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let vol = rx(&[&cs(r"\bvolatile\b|^\s*#")], MULTILINE);
    let Some(opening) = opening else { return Some(vec![]) };
    if vol.search(slice(&clean, sp.0, sp.1), 0).is_some() {
        return Some(vec![]);
    }
    let mut result: Vec<(String, Text)> = vec![];
    let store = rx(&[&cs(r"^([ \t]+)([A-Za-z_]\w*)->([A-Za-z_]\w*)\s*=\s*(-?(?:0[xX][0-9a-fA-F]+|[0-9]+(?:\.[0-9]+)?)[uUlLfF]*)\s*;[ \t]*$")], MULTILINE);
    let matches = finditer(&store, &clean, opening, sp.1);
    for w in matches.windows(2) {
        let (l, r) = (&w[0], &w[1]);
        let (l0, l1) = span(l, 0);
        let (r0, r1) = span(r, 0);
        if clean[l1..r0] != ['\n'] || grp(&clean, l, 1) != grp(&clean, r, 1) || grp(&clean, l, 2) != grp(&clean, r, 2)
            || grp(&clean, l, 3) == grp(&clean, r, 3) || grp(&clean, l, 4) != grp(&clean, r, 4)
        {
            continue;
        }
        let mut t = source[..l0].to_vec();
        t.extend_from_slice(&source[r0..r1]);
        t.push('\n');
        t.extend_from_slice(&source[l0..l1]);
        t.extend_from_slice(slice_from(source, r1));
        result.push(("adjacent_constant_stores".into(), t));
    }
    result.extend(cast_field_stores(source, &clean, opening, sp.1)?);
    let mul = rx(&[&cs(r"\b([A-Za-z_]\w*)\s*\+\s*\(\s*\1\s*<<\s*([0-9]+)\s*\)")], 0);
    let region = slice(&clean, opening, sp.1);
    for m in finditer(&mul, region, 0, region.len()) {
        let (a, b) = (opening + m[0].unwrap(), opening + m[1].unwrap());
        let v = grp(region, &m, 1);
        let n = grp(region, &m, 2);
        let mid = cat(&[&cs("("), &v, &cs(" << "), &n, &cs(") + "), &v]);
        result.push(("shift_add_order".into(), cat(&[&source[..a], &mid, slice_from(source, b)])));
    }
    result.truncate(8);
    Some(result)
}

fn cast_field_stores(source: &[char], clean: &[char], start: usize, end: usize) -> Option<Vec<(String, Text)>> {
    let td = rx(&[&cs(r"\btypedef\s+struct\s*\{\s*(?:s32|int)\s+v\s*;\s*}\s*([A-Za-z_]\w*)\s*;")], 0);
    let pre = &clean[..start.min(clean.len())];
    let views: BTreeSet<Text> = finditer(&td, pre, 0, pre.len()).iter().map(|m| grp(pre, m, 1)).collect();
    if views.is_empty() {
        return Some(vec![]);
    }
    let stores = rx(&[&cs(r"^(?P<indent>[ \t]+)\(\((?P<type>[A-Za-z_]\w*)\s*\*\)\s*\(\(\(char\s*\*\)\s*(?P<base>[A-Za-z_]\w*)\)\s*\+\s*(?P<offset>0x[0-9a-fA-F]+|0|[1-9][0-9]*)\)\)\s*->\s*v\s*=\s*0\s*;[ \t]*$")], MULTILINE);
    let matches = finditer(&stores, clean, start, end);
    let mut result = vec![];
    for w in matches.windows(2) {
        let (l, r) = (&w[0], &w[1]);
        let (l0, l1) = span(l, 0);
        let (r0, r1) = span(r, 0);
        if clean[l1..r0] != ['\n'] {
            continue;
        }
        let before = rstrip(slice(clean, start, l0));
        if !matches!(before.last(), Some(';') | Some('{') | Some('}')) {
            continue;
        }
        if !views.contains(&grp(clean, l, 2)) || (1..=3).any(|k| grp(clean, l, k) != grp(clean, r, k)) {
            continue;
        }
        let mut offs = vec![];
        for h in [l, r] {
            let o = grp(clean, h, 4);
            let v = if o.len() > 1 && o[0] == '0' && (o[1] == 'x' || o[1] == 'X') { py_int(&o, 16)? } else { py_int(&o, 10)? };
            offs.push(v);
        }
        if offs[0] == offs[1] || offs.iter().any(|o| o % 4 != 0) {
            continue;
        }
        let mut t = source[..l0].to_vec();
        t.extend_from_slice(&source[r0..r1]);
        t.push('\n');
        t.extend_from_slice(&source[l0..l1]);
        t.extend_from_slice(slice_from(source, r1));
        result.push(("adjacent_constant_stores".to_string(), t));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter_local.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
