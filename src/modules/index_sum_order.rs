//! index_sum_order.py: the order and grouping of an address sum, `(table + a + b)[i]` and `[a + b]`.
//! Complete for every argument (`_terms` is the typed-kernel spelling: same answers as the pure-Python loop).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, re, slice};
use super::wave3_m_util::{fullmatch, strip};
use super::cs;

type Text = Vec<char>;

/// `_terms(text)`: the top-level `+` split as (start, end) spans; `None` for a top-level `-` that is a difference.
fn terms(text: &[char]) -> Option<Vec<(usize, usize)>> {
    let before = |at: usize| if at == 0 { None } else { Some(text[at - 1]) };
    let after = |at: usize| text.get(at + 1).copied();
    for at in crate::scan::top_offsets(text, &['-'], 2).unwrap() {
        if before(at) != Some('-') && !matches!(after(at), Some('-') | Some('=') | Some('>')) {
            return None;
        }
    }
    let (mut spans, mut start) = (vec![], 0);
    for at in crate::scan::top_offsets(text, &['+'], 2).unwrap() {
        if before(at) != Some('+') && !matches!(after(at), Some('+') | Some('=')) {
            spans.push((start, at));
            start = at + 1;
        }
    }
    spans.push((start, text.len()));
    Some(spans)
}

/// `_quiet(text)`: reads values and assigns nothing.
fn quiet(text: &[char]) -> bool {
    re(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(").search(text, 0).is_none()
}

fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let mut pos = part.opening + 1;
    loop {
        let Some(opening) = (pos..part.end.min(clean.len())).find(|&i| clean[i] == '[') else { break };
        pos = opening + 1;
        let Some(stop) = close(clean, opening, '[', ']') else { continue };
        let closing = stop - 1;
        let inner = slice(clean, opening + 1, closing);
        if let Some(spans) = terms(inner) {
            if spans.len() == 2 && spans.iter().all(|&(a, b)| quiet(&inner[a..b])) {
                let ((a, b), (c, d)) = (spans[0], spans[1]);
                let swapped = cat(&[strip(&inner[c..d]), &cs(" + "), strip(&inner[a..b])]);
                if swapped != strip(inner) {
                    out.push((cs("index_sum_swap"), edit(source, &[(opening + 1, closing, swapped)])));
                }
            }
        }
        if opening > 0 && clean[opening - 1] == ')' {
            let (mut depth, mut at) = (0i64, opening as isize - 1);
            while at >= part.opening as isize {
                depth += (clean[at as usize] == ')') as i64 - (clean[at as usize] == '(') as i64;
                if depth == 0 { break; }
                at -= 1;
            }
            let group = slice(clean, (at + 1) as usize, opening - 1);
            let Some(gspans) = terms(group) else { continue };
            if gspans.len() != 3 || !gspans.iter().all(|&(a, b)| quiet(&group[a..b])) { continue; }
            let ((a, b), (c, d), (e, f)) = (gspans[0], gspans[1], gspans[2]);
            let ident = cs(IDENT);
            if fullmatch(&[&ident], 0, strip(&group[a..b])).is_none() { continue; }
            let regrouped = cat(&[strip(&group[a..b]), &cs(" + ("), strip(&group[c..d]), &cs(" + "), strip(&group[e..f]), &cs(")")]);
            out.push((cs("pointer_sum_regroup"), edit(source, &[((at + 1) as usize, opening - 1, regrouped)])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_sum_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
