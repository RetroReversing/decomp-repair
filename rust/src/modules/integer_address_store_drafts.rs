//! integer_address_store_drafts.py: give m2c's `*(integer expression) = value;` the width of the store in the target.
//! Nothing is left to Python.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::cs;

type S = Vec<char>;
const FAMILY: &str = "integer_address_store";
const LIMIT: usize = 3;

/// `_widths(asm)`: store widths through a register, most frequent first (ties in first-seen order), at most `LIMIT`.
fn widths(asm: &[char]) -> Vec<&'static str> {
    let store = re_m(r"^[^\n]*?\b(sb|sh|sw)\s+\$\w+,\s*(?:-?0x[0-9A-Fa-f]+|-?\d+)\(\$(?!sp\b)\w+\)");
    let mut counts: Vec<(&'static str, usize)> = vec![];
    for m in store.find_all(asm) {
        let w = match group(asm, &m, 1).iter().collect::<String>().as_str() {
            "sb" => "u8",
            "sh" => "u16",
            _ => "s32",
        };
        match counts.iter_mut().find(|c| c.0 == w) {
            Some(c) => c.1 += 1,
            None => counts.push((w, 1)),
        }
    }
    counts.sort_by(|a, b| b.1.cmp(&a.1)); // stable: ties keep first-seen order
    counts.into_iter().take(LIMIT).map(|c| c.0).collect()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    let base = part.opening + 1;
    let untyped = re_m(r"^([ \t]*)\*(\((?:[^;{}]*)\))[ \t]*=(?!=)([^;{}]+);");
    let cast = re(r"\((?:[su](?:8|16|32|64)|f(?:32|64)|void|char|short|int|long|unsigned)\b[^()]*\*+\s*\)");
    let arith = re(r"[+*]");
    let region = slice(&part.clean, base, part.end);
    let mut sites = vec![];
    for m in finditer(&untyped, region, 0, region.len()) {
        let expression = group(region, &m, 2);
        if cast.search(expression, 0).is_some() || arith.search(expression, 0).is_none() {
            continue;
        }
        sites.push(base + m[4].unwrap());
    }
    if sites.is_empty() {
        return vec![];
    }
    widths(asm)
        .into_iter()
        .map(|w| (cs(FAMILY), edit(source, &sites.iter().map(|&a| (a, a, cs(&format!("({w} *)")))).collect::<Vec<_>>())))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_address_store_drafts.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
