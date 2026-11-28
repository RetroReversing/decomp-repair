//! field_width_repairs.py: a field's or a global's type taken from the width and signedness of the target's own loads and
//! stores. `variants(source, name, asm)`; `None` where Python raises (`int(offset, 0)` on a leading-zero decimal such as
//! `010`, or an offset beyond 128 bits), which the dispatch hands back (`ni`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, span, splice, Edit};
use super::wave3_m_util::int0;
use std::collections::BTreeSet;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "field_width";
const NUM: &str = r"-?(?:0x[0-9a-fA-F]+|\d+)";

fn op_type(op: &str) -> &'static str {
    match op {
        "lb" => "s8",
        "lbu" | "sb" => "u8",
        "lh" => "s16",
        "lhu" | "sh" => "u16",
        "lw" | "sw" => "s32",
        "lwc1" | "swc1" => "f32",
        _ => "f64",
    }
}
fn is_store(op: &str) -> bool {
    matches!(op, "sb" | "sh" | "sw" | "swc1" | "sdc1")
}
fn width(t: &str) -> Option<u8> {
    Some(match t {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        "f64" | "double" => 8,
        _ => return None,
    })
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
/// `int(text, 0)` of a `NUM` match; `None` when Python raises or the value is huge.
fn int_of(t: &[char]) -> Option<i128> {
    let (neg, digits) = match t.first() {
        Some('-') => (true, &t[1..]),
        _ => (false, t),
    };
    let v = int0(digits).ok()??;
    let v = i128::try_from(v).ok()?;
    Some(if neg { -v } else { v })
}

/// `_offsets(asm)`: offset -> types (loads win over stores); `None` when Python raises.
fn offsets(asm: &[char]) -> Option<Vec<(i128, BTreeSet<&'static str>)>> {
    let access = re(&format!(
        r"\b(lbu|lb|lhu|lh|lwc1|lw|sb|sh|swc1|sw|ldc1|sdc1)\s+\$\w+\s*,\s*({NUM})?\(\s*\$(\w+)\s*\)"
    ));
    let mut loads: Vec<(i128, BTreeSet<&'static str>)> = vec![];
    let mut stores: Vec<(i128, BTreeSet<&'static str>)> = vec![];
    for m in finditer(&access, asm, 0, asm.len()) {
        let base = st(group(asm, &m, 3));
        if matches!(base.as_str(), "sp" | "fp" | "s8") {
            continue;
        }
        let at = if m[4].is_some() { int_of(group(asm, &m, 2))? } else { 0 };
        let op = st(group(asm, &m, 1));
        let d = if is_store(&op) { &mut stores } else { &mut loads };
        match d.iter_mut().find(|(k, _)| *k == at) {
            Some(e) => {
                e.1.insert(op_type(&op));
            }
            None => d.push((at, BTreeSet::from([op_type(&op)]))),
        }
    }
    let mut out = vec![];
    let mut keys: Vec<i128> = loads.iter().chain(stores.iter()).map(|(k, _)| *k).collect();
    keys.dedup();
    for at in keys {
        if out.iter().any(|(k, _): &(i128, BTreeSet<&str>)| *k == at) {
            continue;
        }
        let l = loads.iter().find(|(k, _)| *k == at).map(|e| e.1.clone());
        let v = match l {
            Some(l) if !l.is_empty() => l,
            _ => stores.iter().find(|(k, _)| *k == at).unwrap().1.clone(),
        };
        out.push((at, v));
    }
    Some(out)
}

/// `_symbols(asm)`: name -> types (loads win).
fn symbols(asm: &[char]) -> Vec<(Text, BTreeSet<&'static str>)> {
    let sym = re(&format!(
        r"\b(lbu|lb|lhu|lh|lwc1|lw|sb|sh|swc1|sw|ldc1|sdc1)\s+\$\w+\s*,\s*%lo\(\s*({IDENT})\s*\)"
    ));
    let mut found: Vec<(Text, Vec<(&'static str, bool)>)> = vec![];
    for m in finditer(&sym, asm, 0, asm.len()) {
        let op = st(group(asm, &m, 1));
        let name = group(asm, &m, 2).to_vec();
        let kind = (op_type(&op), is_store(&op));
        match found.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1.push(kind),
            None => found.push((name, vec![kind])),
        }
    }
    found
        .into_iter()
        .map(|(n, kinds)| {
            let loaded: BTreeSet<&str> = kinds.iter().filter(|(_, s)| !s).map(|(t, _)| *t).collect();
            let all = if loaded.is_empty() { kinds.iter().map(|(t, _)| *t).collect() } else { loaded };
            (n, all)
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let opening = (s0..hi).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let offs = offsets(asm)?;
    let mut edits: Vec<Edit> = vec![];
    let body = &clean[opening..end];
    let tail = re(&format!(r",\s*({IDENT})\s*\*\s*,\s*({NUM})\s*\)$"));
    for m in finditer(&re(r"\bM2C_FIELD\s*\("), body, 0, body.len()) {
        let at = opening + m[1].unwrap();
        let Some(stop) = close_paren(&clean, at - 1) else { continue };
        let inner = &clean[at..stop.max(at).min(clean.len())];
        let Some(t) = tail.search(inner, 0) else { continue };
        let ty = st(group(inner, &t, 1));
        if width(&ty).is_none() {
            continue;
        }
        let off = int_of(group(inner, &t, 2))?;
        let Some((_, kinds)) = offs.iter().find(|(k, _)| *k == off) else { continue };
        if kinds.len() != 1 {
            continue;
        }
        let kind = *kinds.iter().next().unwrap();
        if kind == ty || (width(kind) == width(&ty) && kind.as_bytes()[0] == ty.as_bytes()[0]) {
            continue;
        }
        let (a, b) = span(&t, 1);
        edits.push((at + a, at + b, kind.chars().collect()));
    }
    let syms = symbols(asm);
    let mut declared: Vec<(Text, Text)> = vec![];
    let decl = re_m(&format!(r"^[ \t]*extern\s+({IDENT})\s+({IDENT})\s*;"));
    for m in finditer(&decl, &clean, 0, clean.len()) {
        let start = m[0].unwrap();
        if s0 <= start && start < s1 {
            continue;
        }
        let (n, ty) = (group(&clean, &m, 2).to_vec(), group(&clean, &m, 1).to_vec());
        match declared.iter_mut().find(|(k, _)| *k == n) {
            Some(e) => e.1 = ty,
            None => declared.push((n, ty)),
        }
    }
    for (symbol, was) in &declared {
        let Some((_, kinds)) = syms.iter().find(|(k, _)| k == symbol) else { continue };
        let was = st(was);
        if width(&was).is_none() || kinds.len() != 1 {
            continue;
        }
        let kind = *kinds.iter().next().unwrap();
        if kind == was || (was == "char" && (kind == "s8" || kind == "u8")) {
            continue;
        }
        let sy = st(symbol);
        for m in finditer(&re(&format!(r"(?<![\w.>&]){sy}\b(?!\s*\()")), body, 0, body.len()) {
            let at = opening + m[0].unwrap();
            edits.push((at, at + symbol.len(), format!("(*({kind} *)&{sy})").chars().collect()));
        }
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    let apply = |chosen: &[Edit]| -> Text {
        let mut c = chosen.to_vec();
        c.sort();
        c.reverse();
        splice(source.to_vec(), &c)
    };
    let mut result = vec![(FAMILY.to_string(), apply(&edits))];
    if edits.len() > 1 {
        for e in edits.iter().take(5) {
            result.push((FAMILY.to_string(), apply(std::slice::from_ref(e))));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_width_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
