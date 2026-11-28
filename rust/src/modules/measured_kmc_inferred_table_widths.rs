//! measured_kmc_inferred_table_widths.py: try the widths a target's loads from an inferred byte array indicate.
//!
//! `rows` are `(marker, target, candidate)` triples; the target/candidate loads are read with `fullmatch`.
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{group, re, rstrip, span};
use super::escape;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(Text, Text, Text)]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\bvolatile\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut context = part.clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let load = re(&format!(r"(lb|lbu|lh|lhu|lw)\s+\$\w+,\s*%lo\(({IDENT})\)\(\$\w+\)\Z"));
    let mut widths: BTreeMap<Text, BTreeSet<&str>> = BTreeMap::new();
    for (marker, left, right) in rows {
        if marker.len() == 1 && marker[0] == ' ' {
            continue;
        }
        let (Some(a), Some(b)) = (load.match_at(left, 0), load.match_at(right, 0)) else { continue };
        if group(left, &a, 2) != group(right, &b, 2) {
            continue;
        }
        let bop: String = group(right, &b, 1).iter().collect();
        if bop != "lb" && bop != "lbu" {
            continue;
        }
        let aop: String = group(left, &a, 1).iter().collect();
        if aop == "lhu" || aop == "lw" {
            widths.entry(group(left, &a, 2).to_vec()).or_default().insert(if aop == "lhu" { "u16" } else { "u32" });
        }
    }
    let body = part.body();
    let start = part.opening + 1;
    let access = re(&format!(r"\*\(\s*({IDENT})\s*\+\s*\(\s*({IDENT})\s*\*\s*({NUMBER})\s*\)\s*\)"));
    let after_re = re(r"\s*(?:=(?!=)|[+*/%&|^<>-]=|\+\+|--)");
    let mut edits = vec![];
    for hit in access.find_all(body) {
        let table = group(body, &hit, 1);
        let (h0, h1) = span(&hit, 0);
        let after = &body[h1..];
        let before = rstrip(&body[..h0]);
        let t = esc(table);
        let choices = widths.get(table);
        let n = choices.map_or(0, |c| c.len());
        let ends = before.last() == Some(&'&') || before.ends_with(&['+', '+']) || before.ends_with(&['-', '-']);
        if after_re.match_at(after, 0).is_some()
            || ends
            || n != 1
            || re(&format!(r"\bextern\s+char\s+{t}\s*\[\s*\]\s*;")).search(&context, 0).is_none()
            || re(&format!(r"\bvolatile\b[^;]*\b{t}\b")).search(&context, 0).is_some()
        {
            continue;
        }
        let kind = *choices.unwrap().iter().next().unwrap();
        let mut rep = chars(&format!("*({kind} *)("));
        rep.extend_from_slice(table);
        rep.extend_from_slice(&chars(" + ("));
        rep.extend_from_slice(group(body, &hit, 2));
        rep.extend_from_slice(&chars(" * "));
        rep.extend_from_slice(group(body, &hit, 3));
        rep.extend_from_slice(&chars("))"));
        edits.push((start + h0, start + h1, rep));
    }
    if edits.is_empty() || edits.len() > 4 {
        return vec![];
    }
    let mut result = vec![("measured_inferred_table_widths".to_string(), edit(source, &edits))];
    if edits.len() > 1 {
        for change in &edits {
            result.push(("measured_inferred_table_width".to_string(), edit(source, std::slice::from_ref(change))));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_inferred_table_widths.variants" => {
            let rows: Vec<(Text, Text, Text)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
