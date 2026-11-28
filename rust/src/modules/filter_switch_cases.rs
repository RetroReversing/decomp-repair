//! filter_switch_cases.py: a switch that only filters which values reach the code after it, which m2c leaves empty.
//! `variants(source, name, tables)`: `tables` is a list of `(low, targets)`; the dispatch answers `ni` when a number
//! does not fit 128 bits.
use super::integer_repair_support::view;
use super::pattern_repairs::{close, re, rstrip, slice, slice_from};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "filter_switch_cases";
const LIMIT: usize = 8;

/// `_block(clean, at)`: `(opening brace, index past its closing brace)` of the block at or after `at` (whitespace skipped).
fn block(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let mut brace = at;
    while brace < clean.len() && py_isspace(clean[brace]) { brace += 1; }
    if clean.get(brace) != Some(&'{') { return None }
    let end = close(clean, brace, '{', '}')?;
    if end == 0 { return None }
    Some((brace, end))
}

/// `_empty_switch(clean, block)`.
fn empty_switch(clean: &[char], b: (usize, usize)) -> Option<(usize, usize)> {
    let limit = b.1 - 1;
    let head = re(r"\s*switch\s*\(").match_at(&clean[..limit.min(clean.len())], b.0 + 1)?;
    let hend = head[1].unwrap();
    let end = close(clean, hend - 1, '(', ')')?;
    if end == 0 { return None }
    if super::csource::strip(slice(clean, end, limit)) != [';'] { return None }
    Some((hend, end - 1))
}

/// `_leaves_the_function(clean, opening, at)`.
fn leaves_the_function(clean: &[char], opening: usize, at: usize) -> bool {
    match rstrip(slice(clean, opening, at)).last() {
        Some('{') | Some('}') | Some(';') | Some(':') => {}
        _ => return false,
    }
    let mut heads: Vec<Text> = vec![];
    let mut last = opening + 1;
    for position in opening + 1..at.min(clean.len()) {
        match clean[position] {
            '{' => { heads.push(slice(clean, last, position).to_vec()); last = position + 1; }
            '}' => { if !heads.is_empty() { heads.pop(); } last = position + 1; }
            ';' => last = position + 1,
            _ => {}
        }
    }
    let kw = re(r"\b(?:for|while|do|switch)\b");
    !heads.iter().any(|h| kw.search(h, 0).is_some())
}

fn case_sets(tables: &[(i128, Vec<i128>)]) -> Vec<Vec<i128>> {
    let mut found: Vec<Vec<i128>> = vec![];
    for (low, targets) in tables {
        let mut destinations: Vec<i128> = vec![];
        for t in targets { if !destinations.contains(t) { destinations.push(*t); } }
        if destinations.len() != 2 || !(2..=256).contains(&targets.len()) { continue }
        let mut sets: Vec<Vec<i128>> = destinations.iter().map(|w| targets.iter().enumerate().filter(|(_, t)| *t == w).map(|(i, _)| i as i128).collect()).collect();
        sets.sort_by_key(|s| s.len());
        for values in &sets {
            let bases = if *low == 0 { vec![0] } else { vec![*low, 0] };
            for base in bases {
                let labels: Vec<i128> = values.iter().map(|i| base + i).collect();
                if !found.contains(&labels) { found.push(labels); }
            }
        }
    }
    found
}

pub fn variants(source: &[char], name: &[char], tables: &[(i128, Vec<i128>)]) -> Vec<(Text, Text)> {
    let sets = case_sets(tables);
    if sets.is_empty() { return vec![] }
    let Some(part) = view(source, name) else { return vec![] };
    let void = re(&format!(r"\bvoid\s+{}\s*\(", escape(name).iter().collect::<String>()));
    if void.search(&part.clean, 0).is_none() { return vec![] }
    let clean = &part.clean;
    let mut result: Vec<(Text, Text)> = vec![];
    let if_re = re(r"\bif\s*\(");
    let else_re = re(r"\s*else\b");
    let tail_re = [cs(r"(?:\s|\}|\breturn\s*;)*")];
    let mut at = part.opening;
    // `_IF.finditer(clean, opening, end)`
    let clipped = &clean[..part.end.min(clean.len())];
    let mut hits = vec![];
    let mut adv = false;
    while let Some(m) = if_re.search_from(clipped, at, adv) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        adv = e == s;
        at = e;
        hits.push((s, e));
    }
    for (hs, he) in hits {
        if !leaves_the_function(clean, part.opening, hs) { continue }
        let Some(condition_end) = close(clean, he - 1, '(', ')') else { continue };
        let Some(first) = block(clean, condition_end) else { continue };
        let Some(other) = else_re.match_at(clean, first.1) else { continue };
        let Some(second) = block(clean, other[1].unwrap()) else { continue };
        if fullmatch(&[&tail_re[0]], 0, slice(clean, second.1, part.end)).is_none() { continue }
        for (empty, rest, negate) in [(first, second, false), (second, first, true)] {
            let Some(expression) = empty_switch(clean, empty) else { continue };
            let line = source[..hs].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let mut indent: Text = source[line..hs].to_vec();
            if indent.iter().any(|&c| !py_isspace(c)) { indent = cs("    "); }
            let ind: String = indent.iter().collect();
            let mut condition: Text = slice(source, he, condition_end - 1).to_vec();
            if negate {
                let mut c = cs("!(");
                c.extend_from_slice(&condition);
                c.push(')');
                condition = c;
            }
            let body: Text = rstrip(slice(source, rest.0 + 1, rest.1 - 1)).to_vec();
            for values in &sets {
                let cases: String = values.iter().map(|v| format!("{ind}    case {v}:\n")).collect();
                let mut text: Text = cs("if (");
                text.extend_from_slice(&condition);
                text.extend(cs(&format!(") {{\n{ind}    switch (")));
                text.extend_from_slice(slice(source, expression.0, expression.1));
                text.extend(cs(&format!(") {{\n{cases}{ind}        break;\n{ind}    default:\n{ind}        return;\n{ind}    }}\n{ind}}}\n{ind}{{")));
                text.extend_from_slice(&body);
                text.extend(cs(&format!("\n{ind}}}")));
                let mut whole: Text = source[..hs].to_vec();
                whole.extend_from_slice(&text);
                whole.extend_from_slice(slice_from(source, second.1));
                result.push((cs(FAMILY), whole));
                if result.len() >= LIMIT { return result }
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "filter_switch_cases.variants" => {
            let mut tables: Vec<(i128, Vec<i128>)> = vec![];
            for t in items(a[2]) {
                let parts = items(t);
                let Ok(low) = parts[0].parse::<i128>() else { return Some("ni".into()) };
                let mut targets = vec![];
                for x in items(parts[1]) {
                    let Ok(v) = x.parse::<i128>() else { return Some("ni".into()) };
                    targets.push(v);
                }
                tables.push((low, targets));
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), &tables), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
