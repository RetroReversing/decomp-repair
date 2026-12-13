//! measured_saved_pointer_copy.py: copy an unchanged pointer for a measured final call from a saved register.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{finditer, group, re, re_m, span};
use super::{cs, escape};

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`: `rows` are `(marker, target, candidate)`. `None`: a hexadecimal digit
/// outside ASCII in an assembly row (Python's `int` reads it): keep the Python.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Vec<Text>]) -> Option<Vec<(Text, Text)>> {
    let mut sides = vec![];
    for side in [1, 2] {
        let lines: Vec<Text> = rows.iter().map(|r| r[side].clone()).filter(|l| !l.is_empty()).collect();
        sides.push(normalized_integer_lines(&lines)?.join(&'\n'));
    }
    let (target, candidate) = (&sides[0], &sides[1]);
    if re(r"move \$s0, \$a0\n[^\n]*\nmove \$s1, \$s0").search(target, 0).is_none() {
        return Some(vec![]);
    }
    let Some(call) = re(&format!(r"jal ({IDENT})\nmove \$a0, \$s1")).search(target, 0) else { return Some(vec![]) };
    let callee = group(target, &call, 1).to_vec();
    if re(&format!(r"jal {}\nmove \$a0, \$s0", esc(&callee))).search(candidate, 0).is_none() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let Some(signature) = re(&format!(r"\bs32\s+{}\s*\(\s*void\s*\*\s*({IDENT})\s*\)\s*$", esc(name))).search(&part.clean[..part.opening], 0)
    else { return Some(vec![]) };
    let arg = group(&part.clean, &signature, 1).to_vec();
    if arg == callee {
        return Some(vec![]);
    }
    let mut joined = part.clean.clone();
    joined.push('\n');
    joined.extend_from_slice(header);
    if re(r"\b__repair_saved_pointer\b").search(&joined, 0).is_some() {
        return Some(vec![]);
    }
    let mut both = source.to_vec();
    both.push('\n');
    both.extend_from_slice(header);
    if re_m(&format!(r"^\s*#\s*define\s+(?:{}|{})\b", esc(&arg), esc(&callee))).search(&both, 0).is_some() {
        return Some(vec![]);
    }
    let body = part.body();
    let a = esc(&arg);
    if re(&format!(r"(?&)\s*{a}\b|(?:\+\+|--)\s*{a}\b|\b{a}\s*(?:[+*/&|^-]?=(?!=)|\+\+|--)")).search(body, 0).is_some() {
        return Some(vec![]);
    }
    let returns = finditer(&re(&format!(r"\breturn\s+{}\s*\(\s*({})\s*\)\s*;", esc(&callee), a)), body, 0, body.len());
    if returns.len() != 1 {
        return Some(vec![]);
    }
    let pos = part.opening + 1;
    let m = &returns[0];
    let (s, e) = span(m, 1);
    let mut insert = cs("\n    void *__repair_saved_pointer = ");
    insert.extend_from_slice(&arg);
    insert.push(';');
    Some(vec![(cs("measured_saved_pointer_copy"), edit(source, &[(pos, pos, insert), (pos + s, pos + e, cs("__repair_saved_pointer"))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    match name {
        "measured_saved_pointer_copy.variants" => {
            let rows: Vec<Vec<Text>> = items(a[3]).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
