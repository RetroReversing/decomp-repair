//! call_table_stage.py: a call that indexes one table twice, with the table's base and a narrow index load staged in
//! locals before it. Complete for every argument (no keep-Python domain).
use super::call_global_stage::plain_calls;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, span, strip};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY_INDEX: &str = "call_index_load_stage";
const FAMILY_BASE: &str = "call_table_base_local";
const FAMILY_BOTH: &str = "call_table_stage";
const LIMIT: usize = 6;

/// `re.sub(r'\s+', ' ', t).strip()`.
fn squash(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut gap = false;
    for &c in t {
        if py_isspace(c) {
            gap = true;
        } else {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    out
}

/// `_tables(source, header)`: `[(name, element type)]` in dict order (a later declaration replaces the type in place).
fn tables(source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let array = re(&format!(r"\bextern\s+(?P<type>{IDENT}(?:\s+{IDENT})*?\s*\**)\s*(?P<name>{IDENT})\s*\[[^\]]*\]\s*;"));
    let volatile = re(r"\bvolatile\b");
    let mut found: Vec<(Text, Text)> = vec![];
    for text in [header, source] {
        for hit in array.find_all(text) {
            let kind = squash(grp(text, &hit, 1).unwrap());
            if volatile.search(&kind, 0).is_none() {
                let name = grp(text, &hit, 2).unwrap().to_vec();
                match found.iter_mut().find(|(n, _)| *n == name) {
                    Some((_, v)) => *v = kind,
                    None => found.push((name, kind)),
                }
            }
        }
    }
    found
}

fn balanced(text: &[char]) -> bool {
    let mut depth = 0i64;
    for &c in text {
        depth += (c == '(') as i64;
        depth -= (c == ')') as i64;
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

/// (statement start, end, callee, table name or None, load match caps or None)
type Call = (usize, usize, Text, Option<Text>, Option<Vec<Option<usize>>>);

fn calls(part: &View, tables: &[(Text, Text)]) -> Vec<Call> {
    let impure = re(&format!(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!(?:sizeof)\b){IDENT}\s*\("));
    let load_re = re(&format!(r"(?<![\w.>])(?P<table>{IDENT})\s*\[\s*(?P<load>\*\s*\(\s*\(?\s*(?:s8|u8|s16|u16)\s*\*\s*\)?[^\[\];]*\))\s*\]"));
    let skip: Vec<Text> = tables.iter().map(|(n, _)| n.clone()).collect();
    let mut found = vec![];
    for (start, end, callee, spans) in plain_calls(part, &skip) {
        let text = slice(&part.clean, start, end);
        if spans.iter().any(|&(a, b)| impure.search(slice(&part.clean, a, b), 0).is_some()) {
            continue;
        }
        let mut twice: Vec<Text> = vec![];
        for (name, _) in tables {
            let n = re(&format!(r"(?<![\w.>]){}\s*\[", name.iter().collect::<String>())).find_all(text).len();
            if n >= 2 {
                twice.push(name.clone());
            }
        }
        let loads: Vec<_> = finditer(&load_re, &part.clean, start, end)
            .into_iter()
            .filter(|m| skip.contains(&grp(&part.clean, m, 1).unwrap().to_vec()) && balanced(grp(&part.clean, m, 2).unwrap()))
            .collect();
        found.push((
            start,
            end,
            callee,
            if twice.len() == 1 { Some(twice[0].clone()) } else { None },
            if loads.len() == 1 { Some(loads[0].clone()) } else { None },
        ));
    }
    found
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let tables = tables(source, header);
    let mut cs_: Vec<Call> = calls(&part, &tables).into_iter().filter(|c| c.3.is_some() || c.4.is_some()).collect();
    cs_.truncate(LIMIT);
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let taken: Vec<Text> = re(IDENT).find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let type_of = |t: &[char]| tables.iter().find(|(n, _)| n == t).unwrap().1.clone();

    let build = |call: &Call, base: bool, index: bool| -> Option<Text> {
        let (start, end, callee, table, load) = call;
        let (start, end) = (*start, *end);
        let mut changes: Vec<Edit> = vec![];
        let mut declared: Text = vec![];
        let mut lines: Text = vec![];
        let first = (0..start.min(source.len())).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
        let alone = strip(slice(source, first, start)).is_empty();
        let indent: Text = if alone { slice(source, first, start).to_vec() } else { vec![] };
        let tail = if alone { '\n' } else { ' ' };
        if base {
            let table = table.as_ref().unwrap();
            let mut fresh = table.clone();
            fresh.extend(cs("_base"));
            if taken.contains(&fresh) {
                return None;
            }
            declared.extend(cs("\n  "));
            declared.extend(type_of(table));
            declared.extend(cs(" *"));
            declared.extend_from_slice(&fresh);
            declared.push(';');
            lines.extend_from_slice(&indent);
            lines.extend_from_slice(&fresh);
            lines.extend(cs(" = "));
            lines.extend_from_slice(table);
            lines.push(';');
            lines.push(tail);
            let pat = re(&format!(r"(?<![\w.>]){}(?=\s*\[)", table.iter().collect::<String>()));
            for hit in pat.find_all(slice(&part.clean, start, end)) {
                changes.push((start + hit[0].unwrap(), start + hit[1].unwrap(), fresh.clone()));
            }
        }
        if index {
            let load = load.as_ref().unwrap();
            let mut fresh = callee.clone();
            fresh.extend(cs("_index_stage"));
            if taken.contains(&fresh) {
                return None;
            }
            declared.extend(cs("\n  s32 "));
            declared.extend_from_slice(&fresh);
            declared.push(';');
            lines.extend_from_slice(&indent);
            lines.extend_from_slice(&fresh);
            lines.extend(cs(" = "));
            let (ls, le) = span(load, 2);
            lines.extend_from_slice(&part.clean[ls..le]);
            lines.push(';');
            lines.push(tail);
            changes.push((ls, le, fresh));
        }
        let at = if alone { first } else { start };
        changes.push((at, at, lines));
        changes.push((part.opening + 1, part.opening + 1, declared));
        let text = edit(source, &changes);
        if text.is_empty() { None } else { Some(text) }
    };

    let mut children = vec![];
    for call in &cs_ {
        for (family, base, index) in [(FAMILY_INDEX, false, true), (FAMILY_BASE, true, false), (FAMILY_BOTH, true, true)] {
            if (base && call.3.is_none()) || (index && call.4.is_none()) {
                continue;
            }
            if family == FAMILY_BOTH && !(call.3.is_some() && call.4.is_some()) {
                continue;
            }
            if let Some(t) = build(call, base, index) {
                children.push((family.to_string(), t));
            }
        }
    }
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_table_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
