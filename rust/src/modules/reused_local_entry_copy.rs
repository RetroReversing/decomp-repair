//! reused_local_entry_copy.py: a parameter read through a local that the function reuses later (`L = P;` after the
//! declarations, `P` read as `L` before the local's first assignment), alone or paired with a clobbered second parameter.
//! `variants(source, name)` returns `[(family, new_source)]`. `None` (`ni`): the Python raises (no closing brace for `rfind`).
use super::csource::sub;
use super::entry_parameter_copy_repairs::{after_declarations, parameters, TYPE};
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "reused_local_entry_copy";
const PAIR: &str = "entry_parameter_pair";
const LIMIT: usize = 8;
const SCALARS: &[&str] = &["s8", "u8", "s16", "u16", "s32", "u32", "int", "long", "M2C_UNK", "M2C_UNK32"];
const BLOCKS: &str = r"\b(?:if|else|for|while|switch|case|default|return|goto|break|continue|asm)\b|[{}]|^\s*\w+\s*:(?!:)";
const WRAPPER: &str = r"\bdo\s*\{|\}\s*while\s*\(\s*0\s*\)\s*;?";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is_scalar(kind: &[char]) -> bool {
    SCALARS.contains(&st(kind).as_str())
}

/// `_declared_locals`: `{name: type}` (insertion-ordered) of the plain scalar locals in `clean[start:stop]`.
fn declared_locals(clean: &[char], start: usize, stop: usize) -> Vec<(Text, Text)> {
    let seg = slice(clean, start, stop);
    let mut found: Vec<(Text, Text)> = vec![];
    for m in re(&format!(r"({TYPE})\s+({IDENT})\s*;")).find_all(seg) {
        let ws = re(r"\s+");
        let spaced = sub(&ws, group(seg, &m, 1), &[' ']);
        let kind = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(&spaced)).to_vec();
        if is_scalar(&kind) {
            let n = group(seg, &m, 2).to_vec();
            match found.iter_mut().find(|e| e.0 == n) {
                Some(e) => e.1 = kind,
                None => found.push((n, kind)),
            }
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let (clean, body) = (&part.clean, part.body());
    let end = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}')?;
    let top = after_declarations(clean, part.opening + 1, end);
    let params = parameters(&part);
    let locals = declared_locals(clean, part.opening + 1, top);
    let (blocks, wrapper) = (re_m(BLOCKS), re(WRAPPER));
    let mut result: Vec<(String, Text)> = vec![];
    for (_, param, kind) in &params {
        let p = st(param);
        if !is_scalar(kind) || address_taken(body, param) || re(&format!(r"\b{p}_in\b")).search(clean, 0).is_some() {
            continue;
        }
        for (local, local_kind) in &locals {
            if local_kind != kind || local == param {
                continue;
            }
            let l = st(local);
            let le = st(&escape(local));
            let Some(assignment) = re(&format!(r"(?<![\w.>]){le}\s*=(?!=)")).search(slice(clean, top, end), 0) else { continue };
            let stop = top + assignment[0].unwrap();
            let span = sub(&wrapper, slice(clean, top, stop), &[' ']);
            if blocks.search(&span, 0).is_some() || re(&format!(r"(?<![\w.>]){le}\b")).search(&span, 0).is_some() {
                continue;
            }
            let pat = re(&format!(r"(?<![\w.>]){p}\b"));
            let reads = finditer(&pat, slice(clean, top, stop), 0, usize::MAX);
            if reads.is_empty() || pat.search(slice(clean, stop, end), 0).is_none() {
                continue;
            }
            let mut edits: Vec<(usize, usize, Text)> = reads.iter().map(|m| (top + m[0].unwrap(), top + m[1].unwrap(), local.clone())).collect();
            edits.push((top, top, cs(&format!("\n    {l} = {p};"))));
            result.push((FAMILY.to_string(), edit(source, &edits)));
            for (where_q, other, other_kind) in &params {
                let o = st(other);
                if other == param || address_taken(body, other) || re(&format!(r"\b{o}_in\b")).search(clean, 0).is_some() {
                    continue;
                }
                if re(&format!(r"(?<![\w.>]){o}\b")).find_all(body).len() < 2 {
                    continue;
                }
                let declaration = format!("\n    {} {o};", st(other_kind));
                let copy = format!("\n    {l} = {p};\n    {o} = {o}_in;\n    {o}_in = 0;");
                let mut pair: Vec<(usize, usize, Text)> = edits.iter().filter(|e| e.0 != e.1).cloned().collect();
                pair.push((*where_q, where_q + other.len(), cs(&format!("{o}_in"))));
                if top == part.opening + 1 {
                    pair.push((top, top, cs(&format!("{declaration}{copy}"))));
                } else {
                    pair.push((part.opening + 1, part.opening + 1, cs(&declaration)));
                    pair.push((top, top, cs(&copy)));
                }
                result.push((PAIR.to_string(), edit(source, &pair)));
            }
        }
    }
    result.truncate(2 * LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "reused_local_entry_copy.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
