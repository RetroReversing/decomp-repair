//! loaded_pointee_width.py: the width of a read through a loaded pointer, taken from the target's own load.
use super::csource::{blank, find, splitlines};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, grp, rstrip, span};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeMap;

const FAMILY: &str = "loaded_pointee_width";
const REACH: u32 = 8;
const SITES_MAX: usize = 6;
const KEEPS_FIRST: [&str; 24] = ["sb", "sh", "sw", "swc1", "sdc1", "sd", "swl", "swr", "beq", "bne", "beql", "bnel", "beqz", "bnez",
    "beqzl", "bnezl", "blez", "bgtz", "bltz", "bgez", "jr", "mtc1", "ctc1", "mtc0"];

type Text = Vec<char>;

fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn st(t: &[char]) -> String { t.iter().collect() }

fn narrow(op: &str) -> Option<&'static str> {
    Some(match op { "lb" => "s8", "lbu" => "u8", "lh" => "s16", "lhu" => "u16", _ => return None })
}

/// `_widths(asm)`: the narrow types the target reads through a pointer it had just loaded.
fn widths(asm: &[char]) -> Vec<&'static str> {
    let instruction = re(r"^\s*(?:/\*[^*]*\*/\s*)?([a-z][\w.]*)\s+\$(\w+)(?:\s*,\s*(.*?))?\s*$");
    let label = re(r"\s*(?:\.\w+|\w+):");
    let zero = cs(r"(?:0x0|0)?\(\s*\$(\w+)\s*\)");
    let regs = re(r"\$(\w+)");
    let mut loaded: BTreeMap<String, u32> = BTreeMap::new();
    let mut found: Vec<&'static str> = vec![];
    for line in splitlines(asm) {
        let Some(m) = instruction.match_at(line, 0) else {
            if label.match_at(line, 0).is_some() { loaded.clear(); }
            continue;
        };
        let op = st(grp(line, &m, 1).unwrap());
        let first = st(grp(line, &m, 2).unwrap());
        let rest: Text = grp(line, &m, 3).map(|r| r.to_vec()).unwrap_or_default();
        loaded = loaded.into_iter().filter(|(_, a)| *a < REACH).map(|(r, a)| (r, a + 1)).collect();
        let base = fullmatch(&[zero.as_slice()], 0, &rest);
        if let (Some(n), Some(b)) = (narrow(&op), &base) {
            let reg = st(grp(&rest, b, 1).unwrap());
            if loaded.contains_key(&reg) && !found.contains(&n) { found.push(n); }
        }
        let ages: Vec<u32> = regs.find_all(&rest).iter().filter_map(|r| loaded.get(&st(grp(&rest, r, 1).unwrap())).copied()).collect();
        if op == "jal" || op == "jalr" {
            loaded.clear();
        } else if op == "lw" && first != "sp" && first != "ra" {
            loaded.insert(first, 0);
        } else if matches!(op.as_str(), "addu" | "add" | "daddu") && !ages.is_empty() {
            loaded.insert(first, *ages.iter().min().unwrap());
        } else if !KEEPS_FIRST.contains(&op.as_str()) {
            loaded.remove(&first);
        }
    }
    found
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let ws = widths(asm);
    if ws.is_empty() { return vec![]; }
    let clean = blank(source);
    let Some(o) = clean[span_.0..span_.1.min(clean.len())].iter().position(|&c| c == '{') else { return vec![] };
    let opening = span_.0 + o;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let word = re(r"\*\s*\(?\s*\(\s*(s32|u32|int)\s*\*\s*\)\s*\(*\s*\*");
    let ret = re(r"\breturn$");
    let tailw = re(r"[\w]$");
    let mut sites: Vec<(usize, usize)> = vec![];
    for read in finditer(&word, &clean, opening, end) {
        let before = rstrip(&clean[opening..span(&read, 0).0]);
        let lastc = before.last().copied();
        if lastc == Some(')') || lastc == Some(']') || (tailw.search(before, 0).is_some() && ret.search(before, 0).is_none()) { continue; }
        sites.push(span(&read, 1));
    }
    if sites.is_empty() { return vec![]; }
    let retype = |chosen: &[(usize, usize)], kind: &str| -> Text {
        let mut sorted = chosen.to_vec();
        sorted.sort();
        let mut text = source.to_vec();
        for (a, b) in sorted.iter().rev() {
            let mut n = text[..*a].to_vec();
            n.extend(cs(kind));
            n.extend_from_slice(&text[*b..]);
            text = n;
        }
        text
    };
    let mut result = vec![];
    for kind in ws {
        result.push((cs(FAMILY), retype(&sites, kind)));
        if sites.len() > 1 {
            for site in sites.iter().take(SITES_MAX) { result.push((cs(FAMILY), retype(&[*site], kind))); }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loaded_pointee_width.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
