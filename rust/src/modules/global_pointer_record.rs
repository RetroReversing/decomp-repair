//! global_pointer_record.py: a global pointer the target reloads before each store, declared as a one-member record.
use super::csource::sub;
use super::wave3_i_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashSet;

const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";

fn extern_rx() -> Regex { re(&format!(r"^extern ((?:const )?{ID}) \*({ID});[ \t]*$"), MULTILINE) }
fn scalar_rx() -> Regex { re(&format!(r"^extern ((?:unsigned |signed )?{ID}) ({ID});[ \t]*$"), MULTILINE) }

/// A pattern made of literal pieces, `&str` pieces compiled as written, `&[char]` pieces inserted (already escaped by the caller).
fn pat(parts: &[&[char]], flags: u32) -> Regex { rx(parts, flags) }

fn stores(source: &[char], name: &[char]) -> usize {
    let e = escape(name);
    pat(&[&cs(&format!(r"\*\s*\(\s*{ID}\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(?\s*")), &e, &cs(r"\s*\)?\s*\+[^;=]*\)\s*\)?\s*=(?!=)")], 0).find_all(source).len()
}

fn field_stores(source: &[char], name: &[char]) -> usize {
    pat(&[&cs(r"^[ \t]*M2C_FIELD\s*\(\s*"), &escape(name), &cs(r"\s*,[^;=]*\)\s*=(?!=)")], MULTILINE).find_all(source).len()
}

fn word(name: &[char]) -> Regex { pat(&[&cs(r"\b"), &escape(name), &cs(r"\b")], 0) }

fn written_between(source: &[char], name: &[char]) -> bool {
    let uses: Vec<usize> = word(name).find_all(source).iter().map(|m| m[0].unwrap()).collect();
    if uses.len() < 2 { return false; }
    let store = re(r"(?<![=!<>+\-*/|&^%])(?:[-+*/|&^%]|<<|>>)?=(?!=)|\+\+|--", 0);
    let mem = re(r"\*\s*\(|->|\]|FIELD\s*\(|\bF\s*\(", 0);
    for statement in sl(source, uses[0], *uses.last().unwrap()).split(|&c| c == ';') {
        if store.search(statement, 0).is_some() && mem.search(statement, 0).is_some() { return true; }
    }
    false
}

fn without_address_locals(source: &[char]) -> Vec<Text> {
    let mut result = vec![];
    let ex = extern_rx();
    let globals: HashSet<Text> = ex.find_all(source).iter().map(|m| g(source, m, 2).to_vec()).collect();
    let addr = re(&format!(r"^[ \t]*({ID})[ \t]*=[ \t]*&[ \t]*({ID});[ \t]*\n"), MULTILINE);
    for found in addr.find_all(source) {
        let (local, glob) = (g(source, &found, 1).to_vec(), g(source, &found, 2).to_vec());
        if !globals.contains(&glob) { continue; }
        let text = cat(&[sl(source, 0, found[0].unwrap()), from(source, found[1].unwrap())]);
        let decl = pat(&[&cs(&format!(r"^[ \t]*(?:const )?{ID}[ \t]*\*[ \t]*\*[ \t]*")), &local, &cs(r";[ \t]*\n")], MULTILINE);
        let Some(d) = decl.search(&text, 0) else { continue };
        let text = cat(&[sl(&text, 0, d[0].unwrap()), from(&text, d[1].unwrap())]);
        let paren = |t: &[char]| cat(&[&cs("("), t, &cs(")")]);
        let text = sub(&pat(&[&cs(r"\(\s*\*\s*"), &local, &cs(r"\s*\)")], 0), &text, &paren(&glob));
        let text = sub(&pat(&[&cs(r"\(\(\s*"), &glob, &cs(r"\s*\)\)")], 0), &text, &paren(&glob));
        if word(&local).search(&text, 0).is_none() { result.push(text); }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let _ = name;
    let mut result = records(source, header);
    for inlined in without_address_locals(source) {
        for (family, child) in records(&inlined, header) {
            if family == cs("global_pointer_record") || family == cs("global_pointer_read_record") {
                result.push((cs("global_pointer_base_record"), child));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

fn records(source: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let mut result: Vec<(Text, Text)> = vec![];
    let ex = extern_rx();
    let not_dotted = |glob: &[char]| pat(&[&cs(r"\b"), &escape(glob), &cs(r"\b(?!\s*\.)")], 0);
    for found in ex.find_all(source) {
        let glob = g(source, &found, 2);
        if !header.is_empty() && word(glob).search(header, 0).is_some() { continue; }
        let amp = pat(&[&cs(r"&\s*"), &escape(glob), &cs(r"\b")], 0);
        if stores(source, glob) + field_stores(source, glob) < 2 || amp.search(source, 0).is_some() { continue; }
        let ty = g(source, &found, 1);
        let head = cat(&[sl(source, 0, found[0].unwrap()), &cs("extern struct { "), ty, &cs(" *block; } "), glob, &cs(";")]);
        let rest = sub(&not_dotted(glob), from(source, found[1].unwrap()), &cat(&[glob, &cs(".block")]));
        result.push((cs("global_pointer_record"), cat(&[&head, &rest])));
    }
    for found in ex.find_all(source) {
        let glob = g(source, &found, 2);
        if !header.is_empty() && word(glob).search(header, 0).is_some() { continue; }
        let body = from(source, found[1].unwrap());
        let e = escape(glob);
        let blocked = pat(&[&cs(r"&\s*"), &e, &cs(r"\b|\b"), &e, &cs(r"\s*=(?!=)|(?:\.|->)\s*"), &e, &cs(r"\b")], 0);
        if stores(source, glob) + field_stores(source, glob) >= 2 || !written_between(body, glob) || blocked.search(body, 0).is_some() { continue; }
        let ty = g(source, &found, 1);
        let head = cat(&[sl(source, 0, found[0].unwrap()), &cs("extern struct { "), ty, &cs(" *block; } "), glob, &cs(";")]);
        result.push((cs("global_pointer_read_record"), cat(&[&head, &sub(&not_dotted(glob), body, &cat(&[glob, &cs(".block")]))])));
    }
    for found in scalar_rx().find_all(source) {
        let glob = g(source, &found, 2);
        let ty = g(source, &found, 1);
        if ["struct", "union", "enum"].iter().any(|k| cs(k).as_slice() == ty) || (!header.is_empty() && word(glob).search(header, 0).is_some()) { continue; }
        let e = escape(glob);
        if pat(&[&cs(r"&\s*"), &e, &cs(r"\b")], 0).search(source, 0).is_some() { continue; }
        let updated = pat(&[&cs(r"\b"), &e, &cs(r"\s*(?:[-+*/|&^]|<<|>>)=|\b"), &e, &cs(r"\s*(?:\+\+|--)|(?:\+\+|--)\s*"), &e, &cs(r"\b|\b"), &e, &cs(r"\s*=\s*\(?\s*"), &e, &cs(r"\b")], 0);
        if updated.search(source, 0).is_none() { continue; }
        let head = cat(&[sl(source, 0, found[0].unwrap()), &cs("extern struct { "), ty, &cs(" value; } "), glob, &cs(";")]);
        let rest = sub(&not_dotted(glob), from(source, found[1].unwrap()), &cat(&[glob, &cs(".value")]));
        result.push((cs("global_scalar_record"), cat(&[&head, &rest])));
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_pointer_record.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
