//! call_result_one_local.py: a second call of the same function held in a local of its own, written into the local that
//! held the first result (one variable for both results).
use super::integer_repair_support::view;
use super::pattern_repairs::{group, re, re_m, span, IDENT};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "call_result_one_local";
const LIMIT: usize = 8;

/// `_declared(body, local)`: the declared type of `local` with its whitespace removed, `None` when undeclared.
fn declared(body: &[char], local: &[char]) -> Option<Text> {
    let l: String = local.iter().collect();
    let found = re_m(&format!(
        r"^[ \t]*(?:register\s+)?((?:(?:struct|unsigned|signed|const)\s+)*{IDENT}(?:\s*\*+)?)\s*(?<![\w]){l}\s*;"
    ))
    .search(body, 0)?;
    Some(group(body, &found, 1).iter().filter(|&&c| !py_isspace(c)).copied().collect())
}

/// `variants(source, name)`: children renaming the second call's local to the first's, at most 8.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end.min(part.clean.len())];
    let call_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*(?:\([^()]*\*\s*\)\s*)?({IDENT})\s*\("));
    let calls = call_re.find_all(body);
    let mut out: Vec<(String, Text)> = vec![];
    for index in 0..calls.len() {
        let second = &calls[index];
        for first in &calls[..index] {
            let (keep, drop) = (group(body, first, 1), group(body, second, 1));
            if keep == drop || group(body, first, 2) != group(body, second, 2) {
                continue;
            }
            let Some(kind) = declared(body, keep) else { continue };
            if declared(body, drop).as_ref() != Some(&kind) {
                continue;
            }
            let (k, d): (String, String) = (keep.iter().collect(), drop.iter().collect());
            if re(&format!(r"(?&)\s*(?:{k}|{d})\b")).search(body, 0).is_some() {
                continue;
            }
            let (s0, s1) = span(second, 0);
            if re(&format!(r"(?<![\w.>]){k}\b")).search(&body[s0..], 0).is_some() {
                continue;
            }
            let again = re(&format!(r"(?<=[;{{}}])\s*{d}\s*=(?!=)")).search(body, s1);
            let stop = again.map_or(body.len(), |a| a[0].unwrap());
            let edits: Vec<(usize, usize)> = re(&format!(r"(?<![\w.>]){d}\b"))
                .find_all(&body[..stop])
                .iter()
                .map(|f| span(f, 0))
                .filter(|f| f.0 >= s0)
                .map(|f| (part.opening + f.0, part.opening + f.1))
                .collect();
            let mut child = source.to_vec();
            for (a, b) in edits.into_iter().rev() {
                let mut t = child[..a.min(child.len())].to_vec();
                t.extend_from_slice(keep);
                t.extend_from_slice(&child[b.min(child.len())..]);
                child = t;
            }
            let item = (FAMILY.to_string(), child);
            if !out.contains(&item) {
                out.push(item);
            }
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
        "call_result_one_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
