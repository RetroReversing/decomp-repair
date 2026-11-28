//! labeled_store_scope.py: loop-depth weighting of a constant array store reached through a label.
use super::cs;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use std::collections::BTreeSet;

const FAMILY: &str = "labeled_store_scope";
const LIMIT: usize = 12;

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&context, 0).is_some() {
        return vec![];
    }
    let mut macros: BTreeSet<Vec<char>> = BTreeSet::new();
    for m in finditer(&re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b")), &context, 0, context.len()) {
        macros.insert(group(&context, &m, 1).to_vec());
    }
    let pattern = re(&format!(
        r"(?<![\w:])({IDENT})\s*:(?!:)\s*({IDENT})\s*\[\s*({IDENT}|{NUMBER})\s*\]\s*=\s*({NUMBER})\s*;"
    ));
    let body = part.body();
    let mut out = vec![];
    for hit in finditer(&pattern, body, 0, body.len()) {
        let (g1, g2, g3) = (group(body, &hit, 1), group(body, &hit, 2), group(body, &hit, 3));
        if g1 == cs("case").as_slice() || g1 == cs("default").as_slice() || [g1, g2, g3].iter().any(|g| macros.contains(*g)) {
            continue;
        }
        let start = part.opening + 1 + hit[4].unwrap();
        let end = part.opening + 1 + hit[1].unwrap();
        let statement = slice(source, start, end).to_vec();
        for depth in [1usize, 2, 4] {
            let mut wrapped: Vec<char> = vec![];
            for _ in 0..depth {
                wrapped.extend(cs("do { "));
            }
            wrapped.extend_from_slice(&statement);
            for _ in 0..depth {
                wrapped.extend(cs(" } while (0);"));
            }
            out.push((cs(FAMILY), edit(source, &[(start, end, wrapped)])));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "labeled_store_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
