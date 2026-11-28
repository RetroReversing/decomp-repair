//! constant_store_unsigned.py: a narrow field's constant above the signed range, stored as the unsigned field.
//! Complete for every argument except where Python's `int(text, 0)` would raise (a decimal with a leading zero) or the
//! value exceeds an `i128`: `variants` then answers `None` and dispatch hands back (`ni`).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close_paren, finditer, group, py_int, re, slice_from, span, splice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
const FAMILY: &str = "constant_store_unsigned";
const LIMIT: usize = 6;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0x[0-9a-fA-F]+|\d+";
const TYPE: &str = r"(?:s8|s16|signed\s+char|signed\s+short|short)";

fn unsigned(kind: &str) -> &'static str {
    match kind { "s8" | "signed char" => "u8", _ => "u16" }
}
fn range(kind: &str) -> (i128, i128) {
    match kind { "s8" | "signed char" => (0x80, 0xFF), _ => (0x8000, 0xFFFF) }
}

/// `int(text, 0)` for text a NUMBER pattern matched; `None` where Python raises or the value is too large.
fn int0(text: &[char]) -> Option<i128> {
    if text.len() > 2 && text[0] == '0' && text[1] == 'x' { return py_int(&text[2..], 16) }
    if !text.iter().all(|c| c.is_ascii_digit()) { return None }
    if text.len() > 1 && text[0] == '0' && text.iter().any(|&c| c != '0') { return None }
    py_int(text, 10)
}

/// `_kind(text)`: `' '.join(text.split())`.
fn kind(text: &[char]) -> String {
    let s: String = text.iter().collect();
    let mut parts: Vec<String> = vec![];
    let mut cur = String::new();
    for c in s.chars() {
        if py_isspace(c) { if !cur.is_empty() { parts.push(std::mem::take(&mut cur)) } } else { cur.push(c) }
    }
    if !cur.is_empty() { parts.push(cur) }
    parts.join(" ")
}

fn fits(kind: &str, value: i128, wanted: &BTreeSet<i128>) -> bool {
    let (low, high) = range(kind);
    low <= value && value <= high && wanted.contains(&value)
}

/// `_struct_bodies(clean)`: `(start, end)` of the text inside each struct or union's braces.
fn struct_bodies(clean: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for m in re(r"\b(?:struct|union)\b[^;{}()=]*\{").find_all(clean) {
        let (mut depth, mut at) = (1i64, m[1].unwrap());
        while at < clean.len() && depth != 0 {
            depth += match clean[at] { '{' => 1, '}' => -1, _ => 0 };
            at += 1;
        }
        if depth == 0 { out.push((m[1].unwrap(), at - 1)) }
    }
    out
}

/// `variants(source, name, asm)`; `None`: Python would raise (see the module doc).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]) }
    let positive = re(&format!(r"\b(?:addiu|li|ori)\s+\$\w+\s*,\s*(?:\$(?:zero|0)\s*,\s*)?({NUMBER})\b"));
    let mut wanted: BTreeSet<i128> = BTreeSet::new();
    for m in positive.find_all(asm) {
        let v = int0(group(asm, &m, 1))?;
        if (0x80..=0xFFFF).contains(&v) { wanted.insert(v); }
    }
    if wanted.is_empty() { return Some(vec![]) }
    let clean = blank(source);
    let body = &clean[sp.0..sp.1];
    let value = format!(r"(?<![=!<>+\-*/&|^])=\s*({NUMBER})\s*;");
    let mut sites: Vec<(Option<usize>, Vec<Edit>)> = vec![];
    let typed_re = re(&format!(r",\s*({TYPE})\s*\*\s*,\s*-?(?:{NUMBER})\s*\)$"));
    let after_re = re(&format!(r"\s*{value}"));
    for m in re(r"\bM2C_FIELD\s*\(").find_all(body) {
        let Some(stop) = close_paren(body, m[1].unwrap() - 1) else { continue };
        let inner = &body[m[1].unwrap()..stop];
        let Some(typed) = typed_re.search(inner, 0) else { continue };
        let Some(after) = after_re.match_at(&body[stop..], 0) else { continue };
        let k = kind(group(inner, &typed, 1));
        if fits(&k, int0(group(&body[stop..], &after, 1))?, &wanted) {
            let (a, b) = span(&typed, 1);
            sites.push((None, vec![(sp.0 + m[1].unwrap() + a, sp.0 + m[1].unwrap() + b, cs(unsigned(&k)))]));
        }
    }
    let cast_re = re(&format!(r"\*\s*\(\s*\(?\s*({TYPE})\s*\*\s*\)"));
    let tail_re = re(&format!(r"{value}$"));
    for m in cast_re.find_all(body) {
        let e = m[1].unwrap();
        let Some(stop) = body[e..].iter().position(|&c| c == ';').map(|p| p + e) else { continue };
        let piece = &body[e..stop + 1];
        let Some(after) = tail_re.search(piece, 0) else { continue };
        let k = kind(group(body, &m, 1));
        if fits(&k, int0(group(piece, &after, 1))?, &wanted) {
            let (a, b) = span(&m, 1);
            sites.push((None, vec![(sp.0 + a, sp.0 + b, cs(unsigned(&k)))]));
        }
    }
    let mut assigned: BTreeMap<Text, BTreeSet<i128>> = BTreeMap::new();
    let assign_re = re(&format!(r"(?:->|\.)\s*({IDENT})(?:\s*\[[^\]\[]*\])?\s*{value}"));
    for m in assign_re.find_all(body) {
        assigned.entry(group(body, &m, 1).to_vec()).or_default().insert(int0(group(body, &m, 2))?);
    }
    struct Decl { start: usize, ty: (usize, usize), end: usize, names: Vec<Text>, items: BTreeSet<Text> }
    let mut declared: Vec<Decl> = vec![];
    let member_re = re(&format!(r"(?<![\w])({TYPE})[ \t]+({IDENT}(?:\[\w+\])?(?:\s*,\s*{IDENT}(?:\[\w+\])?)*)\s*;"));
    for (start, end) in struct_bodies(&clean) {
        for m in finditer(&member_re, &clean, start, end) {
            let names: Vec<Text> = group(&clean, &m, 2).split(|&c| c == ',').map(|x| strip(x).to_vec()).collect();
            let k = kind(group(&clean, &m, 1));
            for item in &names {
                let member: Text = item.split(|&c| c == '[').next().unwrap().to_vec();
                if let Some(vs) = assigned.get(&member) {
                    if vs.iter().any(|&v| fits(&k, v, &wanted)) {
                        let at = m[0].unwrap();
                        let idx = match declared.iter().position(|d| d.start == at) {
                            Some(i) => i,
                            None => {
                                declared.push(Decl { start: at, ty: span(&m, 1), end: m[1].unwrap(), names: names.clone(), items: BTreeSet::new() });
                                declared.len() - 1
                            }
                        };
                        declared[idx].items.insert(item.clone());
                    }
                }
            }
        }
    }
    for d in &declared {
        let k = kind(&clean[d.ty.0..d.ty.1]);
        let at = d.start;
        if d.items.len() == d.names.len() {
            sites.push((Some(at), vec![(d.ty.0, d.ty.1, cs(unsigned(&k)))]));
        } else {
            let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let pad = &source[line..at];
            let gap: Text = if strip(pad).is_empty() { let mut g = vec!['\n']; g.extend_from_slice(pad); g } else { vec![' '] };
            let mut text: Text = vec![];
            for (i, item) in d.names.iter().enumerate() {
                if i > 0 { text.extend_from_slice(&gap) }
                text.extend(cs(if d.items.contains(item) { unsigned(&k) } else { &k }));
                text.push(' ');
                text.extend_from_slice(item);
                text.push(';');
            }
            sites.push((Some(at), vec![(at, d.end, text)]));
        }
    }
    if sites.is_empty() { return Some(vec![]) }
    let apply = |chosen: &[&(Option<usize>, Vec<Edit>)]| -> Text {
        let mut edits: Vec<Edit> = chosen.iter().flat_map(|(_, e)| e.iter().cloned()).collect();
        edits.sort();
        edits.reverse();
        splice(source.to_vec(), &edits)
    };
    let all: Vec<&_> = sites.iter().collect();
    let mut result = vec![apply(&all)];
    if sites.len() > 1 {
        for s in sites.iter().take(LIMIT) { result.push(apply(&[s])) }
    }
    let mut seen: Vec<Text> = vec![];
    for r in result { if !seen.contains(&r) { seen.push(r) } }
    let _ = (escape, slice_from);
    Some(seen.into_iter().filter(|t| t != source).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_store_unsigned.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}
