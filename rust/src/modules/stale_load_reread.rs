//! stale_load_reread.py: a load m2c kept in a local, written again at a use that a store or a call separates from it.
//! `variants(source, name)` answers every case itself; nothing is left to Python.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "stale_load_reread";
const LIMIT: usize = 12;

/// `kind in frame_slot_alias_split._SIZES` (every size there is at most four bytes).
fn plain_size(kind: &str) -> bool {
    matches!(kind, "s8" | "u8" | "char" | "signed char" | "unsigned char" | "s16" | "u16" | "short" | "unsigned short"
        | "s32" | "u32" | "int" | "unsigned" | "unsigned int" | "f32" | "float")
}

/// `max(clean.rfind(c, after, start) for c in ';{}') + 1` (0 when none is found).
fn last_boundary(clean: &[char], after: usize, start: usize) -> usize {
    let mut best: isize = -1;
    for i in (after..start.min(clean.len())).rev() {
        if matches!(clean[i], ';' | '{' | '}') { best = i as isize; break; }
    }
    (best + 1) as usize
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let load_re = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT})\s*=\s*\(?(\*\(\(((?:unsigned\s+)?{IDENT})\s*\*\)\s*\(\(\(char\s*\*\)\s*({IDENT})\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\)\))\)?\s*;"
    ));
    let store = re(r"(?<![=!<>])(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    let call = re(&format!(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof)\b)({IDENT})\s*\("));
    let mut found: Vec<(Text, Vec<(usize, usize)>)> = vec![];
    for hit in finditer(&load_re, clean, body_start, part.end) {
        let var = group(clean, &hit, 1);
        let ty = group(clean, &hit, 3);
        let pointer = group(clean, &hit, 4);
        let kind: String = ty.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
        if !plain_size(&kind) || var == pointer { continue; }
        let everything = slice(clean, body_start, part.end);
        let var_e: String = escape(var).iter().collect();
        let ptr_e: String = escape(pointer).iter().collect();
        if finditer(&re(&format!(r"(?<![\w.>]){var_e}\s*=(?!=)")), everything, 0, everything.len()).len() != 1 { continue; }
        let after = span(&hit, 0).1;
        let tail = slice(clean, after, part.end);
        let ptr_write = re(&format!(r"(?<![\w.>]){ptr_e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
        let mut uses = vec![];
        for u in finditer(&re(&format!(r"(?<![\w.>]){var_e}\b(?!\s*=(?!=))")), tail, 0, tail.len()) {
            let (us, ue) = span(&u, 0);
            let start = after + us;
            let between = slice(clean, after, last_boundary(clean, after, start));
            if ptr_write.search(between, 0).is_some() { break; }
            if store.search(between, 0).is_some() || call.search(between, 0).is_some() {
                uses.push((start, after + ue));
            }
        }
        if !uses.is_empty() {
            let mut load = cs("(");
            load.extend_from_slice(group(clean, &hit, 2));
            load.push(')');
            found.push((load, uses));
        }
    }
    let mut result = vec![];
    for (load, uses) in &found {
        for &(start, end) in uses.iter().take(LIMIT) {
            result.push((cs(FAMILY), edit(source, &[(start, end, load.clone())])));
        }
        if uses.len() > 1 {
            let edits: Vec<Edit> = uses.iter().map(|&(s, e)| (s, e, load.clone())).collect();
            result.push((cs(FAMILY), edit(source, &edits)));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stale_load_reread.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
