//! loop_index_cast_strip.py: a short loop's counter used as a subscript through a narrowing cast, written without it.
use super::constant_local_narrow::literal_value;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, group, re, slice, span, Edit};
use super::cs;

const FAMILY: &str = "loop_index_cast_strip";
const NARROW: &str = r"(?:u8|s8|u16|s16|char|signed\s+char|unsigned\s+char|short|unsigned\s+short)";

/// `variants(source, name)`. `None`: the loop bound is a literal Python's `int(text, 0)` rejects (`010`) or does not fit
/// an `i128`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let head_rx = re(&format!(
        r"\bfor\s*\(\s*(?P<i>{IDENT})\s*=\s*0\s*;\s*(?P=i)\s*<\s*(?P<n>{NUMBER})\s*;\s*(?:(?P=i)\s*\+\+|\+\+\s*(?P=i)|(?P=i)\s*\+=\s*1)\s*\)\s*(?P<open>\{{)"
    ));
    let (g_i, g_n, g_open) = (head_rx.names["i"], head_rx.names["n"], head_rx.names["open"]);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut every: Vec<Edit> = vec![];
    for head in finditer(&head_rx, clean, part.opening, part.end) {
        let index = group(clean, &head, g_i);
        let n = group(clean, &head, g_n);
        let trimmed = &n[..n.iter().rposition(|c| !"uUlL".contains(*c)).map_or(0, |p| p + 1)];
        if literal_value(trimmed)? > 128 {
            continue;
        }
        let Some(end) = close(clean, span(&head, g_open).0, '{', '}') else { continue };
        let head_end = span(&head, 0).1;
        let body = slice(clean, head_end, end);
        let word: String = index.iter().collect();
        if re(&format!(r"(?:\+\+|--|(?&))\s*{word}\b|\b{word}\s*(?:\+\+|--|(?:<<|>>|[-+*/%&|^])?=(?!=))")).search(body, 0).is_some() {
            continue;
        }
        let wrapped = re(&format!(r"\[\s*(?P<index>(?:\(\s*{NARROW}\s*\)\s*(?:\(\s*)?)+{word}(?:\s*\))*)\s*\]"));
        let g_index = wrapped.names["index"];
        let mut edits: Vec<Edit> = vec![];
        for hit in finditer(&wrapped, body, 0, body.len()) {
            let text = group(body, &hit, g_index);
            if text.iter().filter(|&&c| c == '(').count() == text.iter().filter(|&&c| c == ')').count() {
                let (a, b) = span(&hit, g_index);
                edits.push((head_end + a, head_end + b, index.to_vec()));
            }
        }
        if !edits.is_empty() {
            let item = (cs(FAMILY), edit(source, &edits));
            if !out.contains(&item) {
                out.push(item);
            }
            for e in &edits {
                if !every.contains(e) {
                    every.push(e.clone());
                }
            }
        }
    }
    if !every.is_empty() && out.len() > 1 {
        let item = (cs(FAMILY), edit(source, &every));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_index_cast_strip.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
