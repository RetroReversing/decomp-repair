//! zero_exit_label_repairs.py: one labelled zero return that the function's other zero exits jump to.
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, group, re, slice, span, splice, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "zero_exit_label";
const LABEL: &str = "__zero_exit";

fn contains_sub(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// `_body(source, name)`: `(clean, opening, end)`.
fn body(source: &[char], name: &[char]) -> Option<(Text, usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    let opening = sp.0 + region.iter().position(|&c| c == '{')?;
    let end = close(&clean, opening, '{', '}')?;
    Some((clean, opening, end))
}

/// `_zero_only(clean, opening, end)`.
fn zero_only(clean: &[char], opening: usize, end: usize) -> BTreeSet<Text> {
    let assigned = re(r"(?<![=!<>+\-*/%&|^])\b(\w+)\s*=(?!=)\s*([^;]+?)\s*;");
    let mut seen: Vec<(Text, Vec<Text>)> = vec![];
    for m in finditer(&assigned, clean, opening, end) {
        let key = group(clean, &m, 1).to_vec();
        let val = super::csource::strip(group(clean, &m, 2)).to_vec();
        match seen.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(val),
            None => seen.push((key, vec![val])),
        }
    }
    let body = slice(clean, opening, end);
    seen.into_iter()
        .filter(|(key, values)| {
            let k: String = key.iter().collect();
            values.iter().all(|v| *v == ['0']) && re(&format!(r"(?&)\s*{k}\b")).search(body, 0).is_none()
        })
        .map(|(k, _)| k)
        .collect()
}

/// `_forced_zero(clean, opening, anchor, value)`.
fn forced_zero(clean: &[char], opening: usize, anchor: usize, value: &[char]) -> bool {
    let region = slice(clean, opening, anchor);
    let v: String = escape(value).iter().collect();
    let if_re = re(r"\bif\s*\(");
    let ret = re(r"\s*\{?\s*return\s+0\s*;");
    let cond_re = re(r"\s*\(?(.*?)\)?\s*!=\s*0\s*\Z");
    for copy in finditer(&re(&format!(r"\b(\w+)\s*=\s*{v}\s*;")), region, 0, region.len()) {
        let held = group(region, &copy, 1);
        for guard in finditer(&if_re, clean, opening + copy[1].unwrap(), anchor) {
            let ge = guard[1].unwrap();
            let Some(stop) = close_paren(clean, ge - 1) else { continue };
            if ret.match_at(slice(clean, stop, stop + 40), 0).is_none() {
                continue;
            }
            let condition = slice(clean, ge, stop - 1);
            let Some(parts) = cond_re.match_at(condition, 0) else { continue };
            for part in group(condition, &parts, 1).split(|&c| c == '|') {
                let p: &[char] = {
                    let mut a = 0;
                    let mut b = part.len();
                    while a < b && matches!(part[a], ' ' | '(' | ')') { a += 1; }
                    while b > a && matches!(part[b - 1], ' ' | '(' | ')') { b -= 1; }
                    &part[a..b]
                };
                if p == held {
                    return true;
                }
            }
        }
    }
    false
}

/// `_anchors(clean, opening, end)`: `(if start, return start, return end)`.
fn anchors(clean: &[char], opening: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let if_re = re(r"\bif\s*\(");
    let anchor = re(r"\s*goto\s+(\w+)\s*;\s*(return\s+([^;]+?)\s*;)\s*\1\s*:");
    let word = re(r"\w+\Z");
    let mut found = vec![];
    for m in finditer(&if_re, clean, opening, end) {
        let Some(stop) = close_paren(clean, m[1].unwrap() - 1) else { continue };
        let Some(tail) = anchor.match_at(clean, stop) else { continue };
        let value = super::csource::strip(group(clean, &tail, 3));
        if value == ['0'] || (word.match_at(value, 0).is_some() && forced_zero(clean, opening, m[0].unwrap(), value)) {
            let (a, b) = span(&tail, 2);
            found.push((m[0].unwrap(), a, b));
        }
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((clean, opening, end)) = body(source, name) else { return vec![] };
    if contains_sub(&clean, LABEL) {
        return vec![];
    }
    let zero_names = zero_only(&clean, opening, end);
    let if_re = re(r"\bif\s*\(");
    let ret_re = re(r"\breturn\s+(\w+)\s*;");
    let guard_re = re(r"\s*(?:\{\s*(?:if\s*\(\s*1\s*\)\s*\{\s*\}\s*)?return\s+0\s*;\s*\}|return\s+0\s*;)\s*goto\s+(\w+)\s*;");
    let mut result: Vec<(Text, Text)> = vec![];
    for (guard_start, ret_start, ret_end) in anchors(&clean, opening, end) {
        let label: Edit = (ret_start, ret_end, cs(&format!("{LABEL}:\n    return 0;")));
        let mut later: Vec<Edit> = vec![];
        for m in finditer(&ret_re, &clean, ret_end, end) {
            let g = group(&clean, &m, 1);
            if g == ['0'] || zero_names.contains(g) {
                later.push((m[0].unwrap(), m[1].unwrap(), cs(&format!("goto {LABEL};"))));
            }
        }
        let mut guards: Vec<Edit> = vec![];
        for m in finditer(&if_re, &clean, opening, guard_start) {
            let Some(stop) = close_paren(&clean, m[1].unwrap() - 1) else { continue };
            let Some(rest) = guard_re.match_at(&clean, stop) else { continue };
            if rest[1].unwrap() <= guard_start {
                let mut r = cs("if (!");
                r.extend_from_slice(slice(source, m[1].unwrap() - 1, stop));
                r.extend(cs(") goto "));
                r.extend_from_slice(group(&clean, &rest, 1));
                r.extend(cs(&format!(";\n    goto {LABEL};")));
                guards.push((m[0].unwrap(), rest[1].unwrap(), r));
            }
        }
        let mut chosen: Vec<Vec<Edit>> = vec![vec![label.clone()]];
        let cat = |parts: &[&Vec<Edit>]| -> Vec<Edit> {
            let mut v = vec![label.clone()];
            for p in parts { v.extend((*p).iter().cloned()); }
            v
        };
        if !later.is_empty() { chosen.push(cat(&[&later])); }
        if !guards.is_empty() { chosen.push(cat(&[&guards])); }
        if !later.is_empty() && !guards.is_empty() { chosen.push(cat(&[&later, &guards])); }
        for mut edits in chosen {
            edits.sort();
            edits.reverse();
            let text = splice(source.to_vec(), &edits);
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_exit_label_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => Some("ni".into()),
    }
}
