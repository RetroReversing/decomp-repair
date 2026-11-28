//! shared_return_goto_inline.py: m2c's `goto __shared_return_0;` written as the `return 0;` its label stands for.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::cs;

const FAMILY: &str = "shared_return_goto_inline";

/// `variants(source, name)`: each `label: return K;` whose label is jumped to loses the label, and each `goto` becomes `return K;`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let text = &part.clean;
    let region = slice(text, part.opening, part.end);
    let label_re = re(&format!(r"\b({IDENT})\s*:\s*return\s+({NUMBER})\s*;"));
    let mut edits = vec![];
    for label in finditer(&label_re, region, 0, region.len()) {
        let start = part.opening + span(&label, 0).0;
        let word = group(region, &label, 1);
        let goto_re = re(&format!(r"\bgoto\s+{}\s*;", word.iter().collect::<String>()));
        let gotos = finditer(&goto_re, region, 0, region.len());
        if gotos.is_empty() {
            continue;
        }
        let whole = group(region, &label, 0);
        let colon = whole.iter().position(|&c| c == ':').unwrap();
        edits.push((start, start + colon + 1, vec![]));
        let mut replacement = cs("return ");
        replacement.extend_from_slice(group(region, &label, 2));
        replacement.push(';');
        for g in gotos {
            let (a, b) = span(&g, 0);
            edits.push((part.opening + a, part.opening + b, replacement.clone()));
        }
    }
    if edits.is_empty() { vec![] } else { vec![(cs(FAMILY), edit(source, &edits))] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_return_goto_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
