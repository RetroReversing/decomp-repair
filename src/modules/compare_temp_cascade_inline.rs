//! compare_temp_cascade_inline.py: m2c's comparison-result temporaries in an if/else-if chain, written as the chain's
//! own comparisons.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const NUM: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const OP: &str = r"==|!=|<=|>=|<|>";

/// `_python_block_end(clean, at, limit)`.
fn block_end(clean: &[char], at: usize, limit: usize) -> usize {
    let mut depth = 0;
    for k in at..limit {
        match clean[k] {
            '{' => depth += 1,
            '}' => { if depth == 0 { return k; } depth -= 1; }
            _ => {}
        }
    }
    limit
}

fn inline(part: &View) -> Vec<Edit> {
    let clean = &part.clean;
    let assign = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*\(?\s*({IDENT})\s*({OP})\s*({NUM})\s*\)?\s*;[ \t]*\n"));
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&assign, clean, part.opening + 1, part.end) {
        let (t, v) = (group(clean, &hit, 1), group(clean, &hit, 2));
        let (te, ve) = (escape(t).iter().collect::<String>(), escape(v).iter().collect::<String>());
        let (hs, he) = span(&hit, 0);
        if t == v || re_m(&format!(r"^[ \t]*[A-Za-z_][\w\s*]*\b{te}\s*;")).search(clean, 0).is_none() { continue; }
        let mut stop = block_end(clean, he, part.end);
        let cut = &clean[..stop.min(clean.len())];
        if let Some(again) = re(&format!(r"(?<![\w.>]){te}\s*=(?!=)")).search(cut, he) { stop = again[0].unwrap(); }
        let range = slice(clean, he, stop);
        let reads = finditer(&re(&format!(r"(?<![\w.>]){te}\b(?!\s*=(?!=))")), range, 0, range.len());
        if reads.is_empty() { continue; }
        let changed = re(&format!(r"(?<![\w.>])(?:{ve}\s*(?:[-+*/&|^]?=(?!=)|\+\+|--)|(?&)\s*{ve}\b|\+\+\s*{ve}|--\s*{ve})"));
        if changed.search(range, 0).is_some() { continue; }
        let s = |k: usize| group(clean, &hit, k).iter().collect::<String>();
        let text = cs(&format!("({} {} {})", s(2), s(3), s(4)));
        edits.push((hs, he, vec![]));
        for m in &reads {
            let (a, b) = span(m, 0);
            edits.push((he + a, he + b, text.clone()));
        }
    }
    edits
}

/// `_terms(text)[0]`: the variable of a `( V op K )` term.
fn term_var(text: &[char]) -> Text {
    let m = re(&format!(r"\(\s*({IDENT})\s*({OP})\s*({NUM})\s*\)")).match_at(text, 0).unwrap();
    group(text, &m, 1).to_vec()
}

fn align(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let clean = &part.clean;
    let term = format!(r"\(\s*{IDENT}\s*(?:{OP})\s*{NUM}\s*\)");
    let conj = re(&format!(r"\b(if)\s*\(\s*({term})\s*(&&|&)\s*({term})\s*\)"));
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for m in finditer(&conj, clean, part.opening + 1, part.end) {
        let (a, b) = (term_var(group(clean, &m, 2)), term_var(group(clean, &m, 4)));
        if a == b { continue; }
        let key = if a <= b { (a, b) } else { (b, a) };
        match groups.iter_mut().find(|(k, _)| *k == key) { Some(g) => g.1.push(m), None => groups.push((key, vec![m])) }
    }
    let mut edits: Vec<Edit> = vec![];
    for (_, hits) in &groups {
        if hits.len() < 3 { continue; }
        let mut orders: Vec<((Text, Text), Vec<&Vec<Option<usize>>>)> = vec![];
        for m in hits {
            let key = (term_var(group(clean, m, 2)), term_var(group(clean, m, 4)));
            match orders.iter_mut().find(|(k, _)| *k == key) { Some(o) => o.1.push(m), None => orders.push((key, vec![m])) }
        }
        if orders.len() != 2 { continue; }
        orders.sort_by_key(|(_, v)| v.len());
        let (low, high) = (&orders[0].1, &orders[1].1);
        if low.len() == high.len() { continue; }
        for m in low {
            let (a, b, j) = (group(clean, m, 2), group(clean, m, 4), group(clean, m, 3));
            let mut text = b.to_vec();
            text.push(' ');
            text.extend_from_slice(j);
            text.push(' ');
            text.extend_from_slice(a);
            edits.push((m[4].unwrap(), m[9].unwrap(), text));
        }
    }
    if edits.is_empty() { source.to_vec() } else { edit(source, &edits) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let edits = inline(&part);
    if edits.is_empty() { return vec![]; }
    let inlined = edit(source, &edits);
    let mut out = vec![inlined.clone()];
    let aligned = align(&inlined, name);
    if aligned != inlined { out.push(aligned); }
    out.into_iter().filter(|c| c != source).map(|c| (cs("compare_temp_cascade_inline"), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_temp_cascade_inline.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
