//! pointer_byte_difference.py: `p - (s32) &sym` written as a byte difference, `(s32) p - (s32) &sym`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::wave5_l_util::*;
use super::cs;

const FAMILY: &str = "pointer_byte_difference";
const FAMILY_ALL: &str = "pointer_byte_difference_all";
const LIMIT: usize = 8;
const BYTE_TYPES: [&str; 9] = ["char", "s8", "u8", "void", "M2C_UNK8", "int8_t", "uint8_t", "Byte", "u_char"];
const QUALIFIERS: [&str; 10] = ["extern", "static", "const", "register", "volatile", "struct", "union", "enum", "signed", "unsigned"];

fn is_in(set: &[&str], t: &[char]) -> bool {
    set.iter().any(|s| s.chars().eq(t.iter().cloned()))
}

/// `_declaration_start(clean, start)`.
fn declaration_start(clean: &[char], start: usize) -> bool {
    let before = rstrip(&clean[..start]);
    if before.is_empty() || ";{}(,".contains(*before.last().unwrap()) {
        return true;
    }
    match re(&format!(r"({IDENT})$")).search(before, 0) {
        Some(w) => is_in(&QUALIFIERS, group(before, &w, 1)),
        None => false,
    }
}

/// `_wide(clean, name)`.
fn wide(clean: &[char], name: &[char]) -> bool {
    let e = esc(name);
    for hit in re(&format!(r"\b({IDENT})\s*(\*+)\s*{e}\b(?!\s*\()")).find_all(clean) {
        if declaration_start(clean, hit[0].unwrap()) {
            return span(&hit, 2).1 - span(&hit, 2).0 > 1 || !is_in(&BYTE_TYPES, group(clean, &hit, 1));
        }
    }
    for hit in re(&format!(r"\b({IDENT})\s+{e}\s*\[")).find_all(clean) {
        if declaration_start(clean, hit[0].unwrap()) && !is_in(&QUALIFIERS, group(clean, &hit, 1)) {
            return !is_in(&BYTE_TYPES, group(clean, &hit, 1));
        }
    }
    false
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let difference = re(&format!(
        r"(?<![\w.])({IDENT})\s*-\s*\(\s*(?:s32|u32|int|unsigned\s+int|unsigned|long)\s*\)\s*(?:&\s*)?{IDENT}\b"));
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&difference, clean, part.opening, part.end) {
        let lhs = group(clean, &hit, 1);
        if is_in(&QUALIFIERS, lhs) || lhs.iter().cloned().eq("return".chars()) || !wide(clean, lhs) {
            continue;
        }
        let before = rstrip(slice(clean, 0, hit[0].unwrap()));
        let ends = |s: &str| before.len() >= s.chars().count() && before[before.len() - s.chars().count()..].iter().cloned().eq(s.chars());
        if ends("*") || ends("&") || ends("->") || ends("(s32)") || ends("(u32)") {
            continue;
        }
        let at = span(&hit, 1).0;
        found.push((at, at, cs("(s32) ")));
    }
    found.truncate(LIMIT);
    let mut out: Vec<(String, Text)> = found.iter().map(|one| (FAMILY.to_string(), edit(source, &[one.clone()]))).collect();
    if found.len() > 1 {
        out.push((FAMILY_ALL.to_string(), edit(source, &found)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_byte_difference.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
