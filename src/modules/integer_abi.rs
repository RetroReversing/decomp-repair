//! integer_abi.py: conservative scalar widths for the app's supported 32-bit repair targets.
//! `scalar` mirrors `integer_abi.scalar(spelling, context='', arch=None, seen=())`. The Python's per-header answer
//! cache (`_entry`, an LRU of blanked headers) only saves time: the answer is a pure function of the arguments, so it
//! is not reproduced; the context is blanked once per call.
use super::csource::blank;
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use std::sync::OnceLock;

/// `ARCHES`.
pub const ARCHES: [&str; 5] = ["mips", "ppc", "x86", "arm", "thumb"];

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn split_ws(t: &[char]) -> Vec<Vec<char>> {
    let mut out: Vec<Vec<char>> = vec![];
    let mut cur: Vec<char> = vec![];
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() { out.push(cur); }
    out
}

fn join(words: &[Vec<char>]) -> Vec<char> {
    let mut out = vec![];
    for (k, w) in words.iter().enumerate() {
        if k > 0 { out.push(' '); }
        out.extend_from_slice(w);
    }
    out
}

/// `scalar(spelling, context, arch, seen)`: `Some((bits, signed))`, or `None` for unknown, conflicting or qualified
/// declarations (and unknown architectures: `arch` `None` is Python's `None`).
pub fn scalar(spelling: &[char], context: &[char], arch: Option<&[char]>, seen: &[Vec<char>]) -> Option<(u32, bool)> {
    let clean = blank(context);
    scalar_in(spelling, &clean, arch, seen)
}

fn scalar_in(spelling: &[char], clean: &[char], arch: Option<&[char]>, seen: &[Vec<char>]) -> Option<(u32, bool)> {
    let arch = arch?;
    if !ARCHES.iter().any(|a| cs(a) == arch) { return None; }
    let spelling = join(&split_ws(spelling));
    static QUAL: OnceLock<Regex> = OnceLock::new();
    let qual = QUAL.get_or_init(|| rx(&[&cs(r"\b(?:volatile|const|_Atomic)\b")], 0));
    if spelling.is_empty() || seen.contains(&spelling) || seen.len() > 8 || qual.search(&spelling, 0).is_some() { return None; }
    let esc = escape(&spelling);
    if rx(&[&cs(r"^\s*#\s*define\s+"), &esc, &cs(r"\b")], MULTILINE).search(clean, 0).is_some() { return None; }
    if rx(&[&cs(r"\btypedef[^;{}]*(?:\(\s*\*\s*"), &esc, &cs(r"\b|\b"), &esc, &cs(r"\s*\[)")], 0).search(clean, 0).is_some() { return None; }
    let defs = rx(&[&cs(r"\btypedef\s+([^;{}]+?)\b"), &esc, &cs(r"\s*;")], 0).find_all(clean);
    if !defs.is_empty() {
        let mut deeper: Vec<Vec<char>> = seen.to_vec();
        deeper.push(spelling.clone());
        let types: Vec<Option<(u32, bool)>> = defs.iter().map(|m| scalar_in(grp(clean, m, 1).unwrap(), clean, Some(arch), &deeper)).collect();
        return if types[0].is_some() && types.iter().all(|t| *t == types[0]) { types[0] } else { None };
    }
    let words = split_ws(&spelling);
    let unsigned = words.iter().any(|w| *w == cs("unsigned"));
    let words: Vec<&Vec<char>> = words.iter().filter(|w| !["signed", "unsigned", "int"].iter().any(|k| **w == cs(k))).collect();
    let is = |v: &[&str]| words.len() == v.len() && words.iter().zip(v).all(|(w, k)| **w == cs(k));
    if is(&["char"]) {
        return if spelling != cs("char") { Some((8, !unsigned)) } else { None };
    }
    if is(&["short"]) { return Some((16, !unsigned)); }
    if words.is_empty() || is(&["long"]) { return Some((32, !unsigned)); }
    if is(&["long", "long"]) { return Some((64, !unsigned)); }
    None
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    Some(match name {
        "integer_abi.scalar" => {
            let arch = if a[2] == "none" { None } else { Some(text(a[2])) };
            let seen: Vec<Vec<char>> = items(a[3]).into_iter().map(text).collect();
            opt(scalar(&text(a[0]), &text(a[1]), arch.as_deref(), &seen), |(bits, sg)| tuple(&[bits.to_string(), b(sg)]))
        }
        _ => return None,
    })
}
