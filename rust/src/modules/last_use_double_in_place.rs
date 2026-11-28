//! last_use_double_in_place.py: a value's last use, doubled, written as `v = v * 2;` before the statement.
//! `_block` is the pure-Python `_python_block` (the typed kernel gives the same answers).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::cs;

const FAMILY: &str = "last_use_double_in_place";
const LIMIT: usize = 4;

/// `_python_block(clean, pos, lo, hi)`: `(start, end)` of the block around `pos`, `None` when it never closes.
pub fn block(clean: &[char], pos: usize, lo: usize, hi: usize) -> Option<(usize, usize)> {
    let (mut depth, mut i) = (0i64, pos);
    while i > lo {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                break;
            }
            depth -= 1;
        }
    }
    let start = i;
    depth = 0;
    for j in pos..hi.min(clean.len()) {
        if clean[j] == '{' {
            depth += 1;
        } else if clean[j] == '}' {
            if depth == 0 {
                return Some((start, j));
            }
            depth -= 1;
        }
    }
    None
}

fn replace_all(t: &[char], needle: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !needle.is_empty() && t[i..].starts_with(needle) {
            i += needle.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if re(r"\bvolatile\b").search(clean, 0).is_some() {
        return vec![];
    }
    let double = re(r"\(\s*([A-Za-z_]\w*)\s*(?:\*\s*2|<<\s*1)\s*\)");
    let statement_rx = re_m(r"^([ \t]*)([^;{}\n][^;{}]*;)");
    let mut out = vec![];
    for st in finditer(&statement_rx, clean, lo, hi) {
        let (st_start, st_end) = span(&st, 0);
        let text2 = group(clean, &st, 2);
        let found = finditer(&double, text2, 0, text2.len());
        if found.len() != 1 {
            continue;
        }
        let var: String = group(text2, &found[0], 1).iter().collect();
        let region = slice(clean, lo, hi);
        if re_m(&format!(r"^[ \t]*(?:s32|u32|int|long|u16|s16|u8|s8)\s+{var}\s*;")).search(region, 0).is_none() {
            continue;
        }
        let Some((b0, b1)) = block(clean, st_start, lo, hi) else { continue };
        let before = slice(clean, b0, st_start);
        let after = slice(clean, st_end, b1);
        let word = re(&format!(r"\b{var}\b"));
        if word.search(after, 0).is_some() || re_m(&format!(r"^\s*{var}\s*=[^=]")).search(before, 0).is_none() {
            continue;
        }
        let whole = group(text2, &found[0], 0);
        if word.search(&replace_all(text2, whole), 0).is_some() {
            continue;
        }
        let at = span(&st, 2).0 + span(&found[0], 0).0;
        let mut text = group(clean, &st, 1).to_vec();
        text.extend(cs(&format!("{var} = {var} * 2;\n")));
        let edits = vec![(st_start, st_start, text), (at, at + whole.len(), cs(&format!("({var})")))];
        out.push((cs(FAMILY), edit(source, &edits)));
        if out.len() == LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "last_use_double_in_place.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
