//! comma_gate_plain.py: m2c's comma-assignment gate written as the plain condition it tests, and a held volatile read
//! used from its local. Complete.
use super::cs;
use super::csource::strip;
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, Edit};
use super::{escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "comma_gate_plain";
const FAMILY_REREAD: &str = "held_volatile_reread";
const IDENT: &str = r"[A-Za-z_]\w*";
const TYPES: [&str; 22] = ["u8", "u16", "u32", "s8", "s16", "s32", "f32", "f64", "int", "unsigned", "char", "short", "long", "float",
    "double", "void", "const", "signed", "struct", "sizeof", "if", "while"];
const MORE_TYPES: [&str; 3] = ["for", "switch", "return"];

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn is_type(t: &[char]) -> bool {
    let s = st(t);
    TYPES.contains(&s.as_str()) || MORE_TYPES.contains(&s.as_str())
}

fn impure(text: &[char]) -> bool {
    if re(r"\+\+|--|(?<![=!<>])=(?!=)|\bvolatile\b").search(text, 0).is_some() {
        return true;
    }
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().any(|m| !is_type(group(text, m, 1)))
}

fn has_call(text: &[char]) -> bool {
    re(&format!(r"\b({IDENT})\s*\(")).find_all(text).iter().any(|m| !is_type(group(text, m, 1)))
}

fn top_comma(text: &[char]) -> Option<usize> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c == ',' && depth == 0 {
            found.push(i);
        }
    }
    if found.len() == 1 { Some(found[0]) } else { None }
}

struct Group {
    start: usize,
    end: usize,
    flag: Text,
    expr: Text,
    rest: Text,
}

fn groups(condition: &[char]) -> Vec<Group> {
    let mut out = vec![];
    for m in re(r"\(").find_all(condition) {
        let start = m[0].unwrap();
        let Some(end) = close_paren(condition, start).filter(|&e| e != 0) else { continue };
        let inner = slice(condition, start + 1, end - 1);
        let Some(comma) = top_comma(inner) else { continue };
        let head_text = &inner[..comma];
        let head = rx(&[&ch(&format!(r"(?:\s*({IDENT})\s*=(?!=)\s*(.+?)\s*)\Z"))], DOTALL).match_at(head_text, 0);
        let rest = strip(&inner[comma + 1..]);
        if let Some(h) = head {
            if !rest.is_empty() {
                out.push(Group { start, end, flag: group(head_text, &h, 1).to_vec(), expr: group(head_text, &h, 2).to_vec(), rest: rest.to_vec() });
            }
        }
    }
    out
}

fn tests(condition: &[char], flag: &[char]) -> Vec<(usize, usize, bool)> {
    let f = esc(flag);
    re(&format!(r"\(\s*{f}\s*(==|!=)\s*0\s*\)|(?<![\w.]){f}\s*(==|!=)\s*0(?![\w.])|!\s*{f}\b"))
        .find_all(condition)
        .iter()
        .map(|m| {
            let op = if m[2].is_some() { Some(group(condition, m, 1)) } else if m[4].is_some() { Some(group(condition, m, 2)) } else { None };
            (m[0].unwrap(), m[1].unwrap(), op == Some(&ch("!=")[..]))
        })
        .collect()
}

fn collapse(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn plain_gate(condition: &[char], whole: &[char]) -> Option<(Text, Text)> {
    let gs = groups(condition);
    if gs.is_empty() {
        return None;
    }
    let flags: BTreeSet<&Text> = gs.iter().map(|g| &g.flag).collect();
    if flags.len() != 1 {
        return None;
    }
    let flag = gs[0].flag.clone();
    let exprs: BTreeSet<Text> = gs.iter().map(|g| collapse(&g.expr)).collect();
    if exprs.len() != 1 {
        return None;
    }
    let expression = gs[0].expr.clone();
    if impure(&expression) || gs.iter().any(|g| impure(&g.rest)) {
        return None;
    }
    let ts = tests(condition, &flag);
    if ts.is_empty() {
        return None;
    }
    let f = esc(&flag);
    let mentions = re(&format!(r"(?<![\w.]){f}\b")).find_all(whole).len();
    let declared = re(&format!(r"\b[A-Za-z_]\w*(?:\s+|\s*\*\s*){f}\s*;")).find_all(whole).len();
    if mentions != gs.len() + ts.len() + declared {
        return None;
    }
    let mut edits: Vec<Edit> = vec![];
    for g in &gs {
        if !gs.iter().any(|a| (a.start, a.end) != (g.start, g.end) && a.start < g.start && g.end <= a.end) {
            edits.push((g.start, g.end, cat(&[&ch("("), &g.rest, &ch(")")])));
        }
    }
    for &(start, end, nonzero) in &ts {
        let text = if nonzero { cat(&[&ch("("), &expression, &ch(")")]) } else { cat(&[&ch("!("), &expression, &ch(")")]) };
        edits.push((start, end, text));
    }
    Some((edit(condition, &edits), flag))
}

fn gate_variants(source: &[char], part: &View) -> Vec<Text> {
    let mut out = vec![];
    let whole = slice(&part.clean, part.opening, part.end);
    for m in re(r"\bif\s*\(").find_all(whole) {
        let start = part.opening + m[1].unwrap() - 1;
        let Some(stop) = close_paren(&part.clean, start).filter(|&s| s != 0) else { continue };
        let condition = slice(source, start, stop);
        let Some((text, flag)) = plain_gate(condition, whole) else { continue };
        let mut edits: Vec<Edit> = vec![(start, stop, text)];
        let decl = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*(?:[ \t]+|[ \t]*\*[ \t]*){}[ \t]*;[ \t]*\n", esc(&flag))).search(whole, 0);
        if let Some(d) = decl {
            edits.push((part.opening + d[0].unwrap(), part.opening + d[1].unwrap(), vec![]));
        }
        out.push(edit(source, &edits));
    }
    out
}

fn reread_variants(source: &[char], part: &View) -> Vec<Text> {
    let mut out = vec![];
    let pattern = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*(\*\s*\(\(volatile\s+[^;]*?\)[^;]*\))\s*;[ \t]*\n"));
    let clean = &part.clean;
    for m in finditer(&pattern, clean, part.opening, part.end) {
        let (local, volatile) = (group(clean, &m, 2), group(clean, &m, 3));
        let (mstart, mend) = (m[0].unwrap(), m[1].unwrap());
        let rest = slice(clean, mend, part.end);
        let Some(found) = re(r"\bif\s*\(").search(rest, 0) else { continue };
        let between = &rest[..found[0].unwrap()];
        if between.iter().any(|&c| c == '{' || c == '}')
            || re(&format!(r"(?<![\w.]){}\b|\blabel\b|:", esc(local))).search(between, 0).is_some()
            || has_call(between)
        {
            continue;
        }
        let opening = mend + found[1].unwrap() - 1;
        let Some(stop) = close_paren(clean, opening).filter(|&s| s != 0) else { continue };
        let condition = slice(clean, opening, stop);
        let v = esc(volatile);
        let mut edits: Vec<Edit> = re(&format!(r"\(\s*{v}\s*\)|{v}"))
            .find_all(condition)
            .iter()
            .map(|h| (opening + h[0].unwrap(), opening + h[1].unwrap(), local.to_vec()))
            .collect();
        if edits.is_empty() {
            continue;
        }
        if let Some(last) = (0..=between.len().saturating_sub(8)).rev().find(|&i| between.len() >= 8 && between[i..i + 8] == ch("volatile")[..]) {
            let Some(semi) = between[last..].iter().position(|&c| c == ';').map(|p| p + last) else { continue };
            let at = mend + semi + 1;
            let line = source[mstart..mend].to_vec();
            let newline = source[at.min(source.len())..].iter().position(|&c| c == '\n').map(|p| p + at);
            let place = newline.map_or(at, |n| n + 1);
            edits.push((mstart, mend, vec![]));
            edits.push((place, place, line));
        }
        out.push(edit(source, &edits));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    let gates = gate_variants(source, &part);
    let rereads = reread_variants(source, &part);
    out.extend(gates.iter().map(|t| (FAMILY.to_string(), t.clone())));
    out.extend(rereads.into_iter().map(|t| (FAMILY_REREAD.to_string(), t)));
    if let Some(gate) = gates.first() {
        if let Some(again) = view(gate, name) {
            out.extend(reread_variants(gate, &again).into_iter().map(|t| (FAMILY.to_string(), t)));
        }
    }
    let mut dedup: Vec<(String, Text)> = vec![];
    for item in out {
        if !dedup.contains(&item) {
            dedup.push(item);
        }
    }
    dedup
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comma_gate_plain.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
