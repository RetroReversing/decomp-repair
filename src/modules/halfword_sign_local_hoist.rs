//! halfword_sign_local_hoist.py: a halfword counter's sign-extended copy, taken in a word local right after the counter is read.
//! `None` from `variants`: `statements` refused the body (the Python would wrap or raise); the caller keeps the Python.
use super::arm_block_support::statements;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, slice, slice_from, span, finditer, group};
use super::wave3_m_util::{fullmatch, grp};
use super::escape;

const COPY: &str = "halfword_sign_copy_hoist";
const NAMED: &str = "halfword_sign_named_copy";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_assigns(text, name)`.
fn assigns(text: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(r"(?<![\w.>&]){n}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)")).search(text, 0).is_some()
}

fn line_start(source: &[char], at: usize) -> usize {
    source[..at.min(source.len())].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1)
}

fn lead(t: &[char]) -> Vec<char> {
    t.iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect()
}

fn cat(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn cs(s: &str) -> Vec<char> {
    s.chars().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let units = statements(clean, part.opening as isize + 1, part.end as isize - 1)?;
    let mut out: Vec<(&str, Vec<char>)> = vec![];
    let mut add = |family: &'static str, text: Vec<char>, out: &mut Vec<(&str, Vec<char>)>| {
        if text != source && !out.iter().any(|(f, t)| *f == family && *t == text) {
            out.push((family, text));
        }
    };
    let places = |assign: usize| -> Vec<usize> {
        let mut found = vec![units[assign].1];
        let after = assign + 1;
        if after < units.len() && !slice(clean, units[after].0, units[after].1).contains(&'{') {
            found.push(units[after].1);
        }
        found
    };
    let nl = clean[part.opening..].iter().position(|c| *c == '\n').map_or(0, |p| p + part.opening + 1);
    let head = {
        let h = lead(slice_from(source, nl));
        if h.is_empty() { cs("    ") } else { h }
    };
    let copy_pat = cs(&format!(r"(?P<n>{IDENT})\s*=\s*\(s16\)\s*(?P<t>{IDENT})\s*;"));
    let copy_names = re(&String::from_iter(copy_pat.iter())).names.clone();
    let whole_body = slice(clean, part.opening, part.end);
    for (at, &(start, end)) in units.iter().enumerate() {
        let Some(copy) = fullmatch(&[&copy_pat], 0, slice(clean, start, end)) else { continue };
        let unit = slice(clean, start, end);
        let (t, n) = (grp(unit, &copy, copy_names["t"]).unwrap().to_vec(), grp(unit, &copy, copy_names["n"]).unwrap().to_vec());
        let assign_rx = re(&format!(r"{}\s*=(?!=)", esc(&t)));
        let assign: Vec<usize> = (0..at).filter(|&i| assign_rx.match_at(slice(clean, units[i].0, units[i].1), 0).is_some()).collect();
        if assign.len() != 1 {
            continue;
        }
        for place in places(assign[0]) {
            if place >= start {
                continue;
            }
            let between = slice(clean, place, start);
            if re(&format!(r"\b{}\b", esc(&n))).search(between, 0).is_some()
                || assigns(between, &t)
                || re(&format!(r"(?&)\s*{}\b", esc(&t))).search(whole_body, 0).is_some()
            {
                continue;
            }
            let line = line_start(source, start);
            let indent = lead(slice_from(source, line));
            let row_end = match source[end.min(source.len())..].iter().position(|c| *c == '\n') {
                Some(p) => end + p + 1,
                None => source.len(),
            };
            let insert = cat(&[&cs("\n"), &indent, &n, &cs(" = (s16) "), &t, &cs(";")]);
            add(COPY, edit(source, &[(line, row_end, vec![]), (place, place, insert)]), &mut out);
        }
    }
    if !out.is_empty() {
        return Some(out.into_iter().map(|(f, t)| (f.to_string(), t)).collect());
    }
    let narrow = re(&format!(r"\(s16\)\s*(?P<t>{IDENT})\b"));
    let g_t = narrow.names["t"];
    let mut uses: Vec<(Vec<char>, Vec<(usize, usize)>)> = vec![];
    for hit in finditer(&narrow, clean, part.opening, part.end) {
        let t = group(clean, &hit, g_t).to_vec();
        let sp = span(&hit, 0);
        match uses.iter_mut().find(|u| u.0 == t) {
            Some(u) => u.1.push(sp),
            None => uses.push((t, vec![sp])),
        }
    }
    for (t, hits) in &uses {
        if hits.len() < 2 || re(&format!(r"(?&)\s*{}\b", esc(t))).search(whole_body, 0).is_some() {
            continue;
        }
        let assign_rx = re(&format!(r"{}\s*=(?!=)", esc(t)));
        let assign: Vec<usize> = (0..units.len()).filter(|&i| assign_rx.match_at(slice(clean, units[i].0, units[i].1), 0).is_some()).collect();
        if assign.len() != 1 || (assign[0] + 1..units.len()).any(|i| assigns(slice(clean, units[i].0, units[i].1), t)) {
            continue;
        }
        let fresh = cat(&[t, &cs("_s16")]);
        if re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
            continue;
        }
        for place in places(assign[0]) {
            if hits.iter().any(|h| h.0 < place) {
                continue;
            }
            let indent = lead(slice_from(source, line_start(source, units[assign[0]].0)));
            let mut edits: Vec<(usize, usize, Vec<char>)> = hits.iter().map(|h| (h.0, h.1, fresh.clone())).collect();
            edits.push((place, place, cat(&[&cs("\n"), &indent, &fresh, &cs(" = (s16) "), t, &cs(";")])));
            edits.push((nl, nl, cat(&[&head, &cs("s32 "), &fresh, &cs(";\n")])));
            add(NAMED, edit(source, &edits), &mut out);
        }
    }
    Some(out.into_iter().map(|(f, t)| (f.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_sign_local_hoist.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
