//! local_element_read_sign.py: one element of a local byte or halfword array read with the other sign, cast to the
//! target's type (one child per read, then all together).
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span, lstrip};
use super::{cs, escape};
use std::collections::BTreeSet;

const FAMILY: &str = "local_element_read_sign";
const LIMIT: usize = 6;
/// declared type -> (the target's load that disagrees, the type that gives it), in the Python dict's order.
const OTHER: [(&str, &str, &str); 8] = [
    ("s8", "lbu", "u8"), ("u8", "lb", "s8"), ("s16", "lhu", "u16"), ("u16", "lh", "s16"),
    ("signed char", "lbu", "u8"), ("unsigned char", "lb", "s8"), ("short", "lhu", "u16"), ("unsigned short", "lh", "s16"),
];

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let load_rx = re(r"\b(lbu|lb|lhu|lh)\s+\$\w+\s*,\s*(?:0[xX][0-9a-fA-F]+|\d+)?\(\$sp\)");
    let loads: BTreeSet<Vec<char>> = load_rx.find_all(asm).iter().map(|m| group(asm, m, 1).to_vec()).collect();
    if loads.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let mut keys: Vec<&str> = OTHER.iter().map(|o| o.0).collect();
    keys.sort_by(|a, b| b.len().cmp(&a.len()));
    let array_rx = re(&format!(
        r"(?<![\w.>])(?P<type>{})\s+(?P<name>{IDENT})\s*\[\s*{NUMBER}\s*\]\s*;", keys.join("|")
    ));
    let (g_type, g_name) = (array_rx.names["type"], array_rx.names["name"]);
    let tail_rx = re(r"(?:\+\+|--|\[|(?:<<|>>|[+\-*/%&|^])?=(?!=))");
    let amp_rx = re(r"(?<!&)&$");
    let mut found = vec![];
    for declared in finditer(&array_rx, clean, part.opening + 1, part.end) {
        let ty: String = group(clean, &declared, g_type).iter().collect();
        let (_, load, kind) = *OTHER.iter().find(|o| o.0 == ty).unwrap();
        if !loads.contains(&cs(load)) {
            continue;
        }
        let (_, decl_end) = span(&declared, 0);
        let word: String = escape(group(clean, &declared, g_name)).iter().collect();
        let read_rx = re(&format!(r"(?<![\w.>]){word}\s*\[\s*{NUMBER}\s*\]"));
        let cast_rx = re(&format!(r"\(\s*{kind}\s*\)$"));
        let mut edits = vec![];
        for hit in read_rx.find_all(slice(clean, 0, part.end)) {
            let (hs, he) = span(&hit, 0);
            if hs < decl_end {
                continue;
            }
            let before = rstrip(slice(clean, 0, hs));
            let after = lstrip(slice(clean, he, clean.len()));
            if tail_rx.match_at(after, 0).is_some() || before.ends_with(&['+', '+']) || before.ends_with(&['-', '-'])
                || amp_rx.search(before, 0).is_some()
            {
                continue;
            }
            if cast_rx.search(rstrip(slice(clean, 0, hs)), 0).is_some() {
                continue;
            }
            edits.push((hs, hs, cs(&format!("({kind}) "))));
        }
        for one in edits.iter().take(LIMIT) {
            found.push((cs(FAMILY), edit(source, &[one.clone()])));
        }
        if edits.len() > 1 {
            found.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    found.truncate(LIMIT + 1);
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_element_read_sign.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
