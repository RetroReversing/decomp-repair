//! named_sum_difference.py: a local plus a constant that meets another value in a `+` or `-`, named by an assignment
//! inside the expression. Texts are `&[char]`, every index a code-point offset.
use super::integer_repair_support::{edit, view, View, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span};
use super::cs;

const NAMED: &str = "named_sum_difference";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn local_type(part: &View, name: &[char]) -> Option<Text> {
    let n: String = name.iter().collect();
    let found = re(&format!(r"(?<![\w.>])({INTEGER})\s+{n}\s*[;,=)]")).find_all(slice(&part.clean, 0, part.end));
    found.last().map(|m| group(&part.clean, m, 1).to_vec())
}

/// `_meets_a_value(clean, start, end)`.
fn meets_a_value(clean: &[char], start: usize, end: usize) -> bool {
    if let Some(after) = re(r"\s*([+-])(?![+\-=>])\s*").match_at(slice(clean, end, clean.len()), 0) {
        return re(&format!(r"{NUMBER}\b")).match_at(slice(clean, end + after[1].unwrap(), clean.len()), 0).is_none();
    }
    let before = rstrip(slice(clean, 0, start));
    match before.last() {
        Some('+') | Some('-') => {}
        _ => return false,
    }
    if before.len() >= 2 && before[before.len() - 2] == before[before.len() - 1] { return false; }
    let operand = rstrip(&before[..before.len() - 1]);
    re(r"[\w)\]]$").search(operand, 0).is_some() && re(&format!(r"(?<![\w.]){NUMBER}$")).search(operand, 0).is_none()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() { return vec![]; }
    let clean = &part.clean;
    let mut fresh = "named_sum".to_string();
    let mut number = 2;
    while re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
        fresh = format!("named_sum_{number}");
        number += 1;
    }
    let sum = re(&format!(r"\(\s*([A-Za-z_]\w*)\s*([+-])\s*({NUMBER})\s*\)"));
    let unsigned = re(r"^(?:u32|unsigned\s+int)\Z");
    let mut found = vec![];
    for hit in finditer(&sum, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        if re(r"[\w\]]$").search(rstrip(slice(clean, 0, hs)), 0).is_some() || !meets_a_value(clean, hs, he) { continue; }
        let local = group(clean, &hit, 1);
        let Some(declared) = local_type(&part, local) else { continue };
        let kind = if unsigned.search(&declared, 0).is_some() { "unsigned int" } else { "int" };
        let mut total = cs(&format!("({fresh} = "));
        total.extend_from_slice(local);
        total.push(' ');
        total.extend_from_slice(group(clean, &hit, 2));
        total.push(' ');
        total.extend_from_slice(group(clean, &hit, 3));
        total.push(')');
        let declaration = cs(&format!("\n    {kind} {fresh};"));
        found.push((NAMED.to_string(), edit(source, &[(part.opening + 1, part.opening + 1, declaration), (hs, he, total)])));
        if found.len() >= LIMIT { break; }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "named_sum_difference.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
