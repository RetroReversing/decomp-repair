//! deref_sum_locals.py: a pointer sum under a field access, kept in a pointer local on the line before.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, py_int, re, slice, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "deref_sum_local";
const LIMIT: usize = 7;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

/// `int(text, 0)` for the `NUM` spellings: `None` where Python raises (a nonzero number with leading zeros).
fn int0(t: &[char]) -> Option<i128> {
    if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(t, 16);
    }
    if t.iter().all(|&c| c == '0') {
        return Some(0);
    }
    if t[0] == '0' {
        return None;
    }
    py_int(t, 10)
}

/// `_statement_start(clean, at, opening)`.
fn statement_start(clean: &[char], at: usize, opening: usize) -> usize {
    let (mut depth, mut start) = (0i32, opening + 1);
    for i in opening + 1..at.min(clean.len()) {
        let ch = clean[i];
        depth += (ch == '(') as i32 - (ch == ')') as i32;
        if depth == 0 && (ch == ';' || ch == '{' || ch == '}') {
            start = i + 1;
        }
    }
    start
}

type Site = (usize, usize, Text, String);

/// `_sites(source, clean, opening, end)`: `(start, end, sum text, template with {p})` in text order; `None` where
/// the Python raises (a scale or offset such as `010`).
fn sites(clean: &[char], opening: usize, end: usize) -> Option<Vec<Site>> {
    let mut found: Vec<Site> = vec![];
    let sum = re(&format!(
        r"\s*\(*\s*({IDENT})\s*\+\s*\(\s*([\w ]+?)\s*\*\s*({NUM})\s*\)\s*\)*\s*\Z"
    ));
    for hit in finditer(&re(r"\(\s*char\s*\*\s*\)\s*\("), clean, opening, end) {
        let Some(stop) = close_paren(clean, hit[1].unwrap() - 1) else { continue };
        if stop == 0 {
            continue;
        }
        let inner = slice(clean, hit[1].unwrap(), stop - 1);
        if let Some(m) = sum.match_at(inner, 0) {
            let mut text = group(inner, &m, 1).to_vec();
            text.extend(cs(" + ("));
            text.extend_from_slice(strip(group(inner, &m, 2)));
            text.extend(cs(" * "));
            text.extend_from_slice(group(inner, &m, 3));
            text.push(')');
            found.push((hit[0].unwrap(), stop, text, "(char *)({p})".to_string()));
        }
    }
    let grid = re(&format!(
        r"\(\(\s*([su](?:8|16|32)|f32)\s*\(\s*\*\s*\)\s*\[\s*{NUM}\s*\]\s*\)\s*({IDENT})\s*\)\s*\[\s*({IDENT})\s*\]\s*\[\s*({NUM})\s*\]"
    ));
    for hit in finditer(&grid, clean, opening, end) {
        let kind: String = group(clean, &hit, 1).iter().collect();
        let size: i128 = match kind.as_str() {
            "s8" | "u8" => 1,
            "s16" | "u16" => 2,
            _ => 4,
        };
        let offset = int0(group(clean, &hit, 4))? * size;
        let mut text = group(clean, &hit, 2).to_vec();
        text.extend(cs(" + ("));
        text.extend_from_slice(group(clean, &hit, 3));
        text.extend(cs(&format!(" * {size})")));
        found.push((hit[0].unwrap(), hit[1].unwrap(), text, format!("(*({kind} *)((char *)({{p}}) + 0x{offset:X}))")));
    }
    found.sort();
    Some(found)
}

/// `variants(source, name)`. `None`: the Python raises (see `sites`).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let region = slice(&clean, opening, end);
    if region.contains(&'#') || re(r"\b(?:volatile|asm)\b").search(region, 0).is_some() {
        return Some(vec![]);
    }
    let mut chosen_sites: Vec<(usize, usize, Text, String, usize)> = vec![];
    let skip = re(r"\b(?:for|while|do|return|goto|else|switch)\b");
    for (start, stop, text, template) in sites(&clean, opening, end)? {
        let at = statement_start(&clean, start, opening);
        if skip.search(slice(&clean, at, start), 0).is_some() {
            continue;
        }
        chosen_sites.push((start, stop, text, template, at));
    }
    if chosen_sites.is_empty() {
        return Some(vec![]);
    }
    let made = |chosen: &[&(usize, usize, Text, String, usize)]| -> Option<Text> {
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut declarations: Text = vec![];
        for (number, (start, stop, text, template, at)) in chosen.iter().map(|c| &**c).enumerate() {
            let pointer = format!("__repair_ptr{}", number + 1);
            declarations.extend(cs(&format!("    void *{pointer};\n")));
            let rest = &source[(*at).min(source.len())..];
            let lead_len = rest.iter().take_while(|&&c| py_isspace(c)).count();
            let lead = &rest[..lead_len];
            let indent: Text = match lead.iter().rposition(|&c| c == '\n') {
                Some(p) => lead[p + 1..].to_vec(),
                None => lead.to_vec(),
            };
            edits.push((*start, *stop, cs(&template.replace("{p}", &pointer))));
            let mut ins = cs(&format!("{pointer} = "));
            ins.extend_from_slice(text);
            ins.extend(cs(";\n"));
            ins.extend_from_slice(&indent);
            edits.push((at + lead_len, at + lead_len, ins));
        }
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, new) in edits.iter().rev() {
            let (a, b) = ((*a).min(text.len()), (*b).min(text.len()));
            let mut t = text[..a].to_vec();
            t.extend_from_slice(new);
            if b >= a {
                t.extend_from_slice(&text[b..]);
            } else {
                t.extend_from_slice(&text[b..]);
            }
            text = t;
        }
        let head = text[sp.0.min(text.len())..].iter().position(|&c| c == '{')? + sp.0 + 1;
        let mut out = text[..head].to_vec();
        out.push('\n');
        while declarations.last() == Some(&'\n') {
            declarations.pop();
        }
        out.extend(declarations);
        out.extend_from_slice(&text[head..]);
        Some(out)
    };
    let mut result: Vec<Text> = vec![];
    if chosen_sites.len() > 1 {
        result.push(made(&chosen_sites.iter().collect::<Vec<_>>())?);
    }
    let room = LIMIT - result.len();
    for site in chosen_sites.iter().take(room) {
        result.push(made(&[site])?);
    }
    Some(result.into_iter().filter(|t| t != source).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deref_sum_locals.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
