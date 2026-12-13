//! branch_copy_zero_chain.py: a copy kept apart from its source by a zero the guarded block stores through it.
//! `None` (`ni`): a helper the Python would raise in (`c_scan` index errors), which cannot occur for these positions.
use super::c_scan::{enclosing_block, header_before};
use super::csource::sub;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const LIMIT: usize = 8;
const NUMBER_: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
/// `clean.rfind('\n', lo, hi)` (hi >= 0 here; clipped); -1 when absent.
fn rfind_nl(t: &[char], lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    (lo..hi).rev().find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

fn local(clean: &[char], part: &View, start: usize, name: &[char]) -> bool {
    re_m(&format!(r"^[ \t]*(?!return\b)(?:(?:unsigned|signed)[ \t]+)?{IDENT}[ \t*]+(?:{IDENT}[ \t]*,[ \t*]*)*{}[ \t]*(?:[;,])", g(name)))
        .search(slice(clean, part.opening, start), 0).is_some()
}

fn in_loop(clean: &[char], opening: usize, at: usize) -> Option<bool> {
    let lp = re(r"\b(?:for|while|do)\b");
    let mut brace = enclosing_block(clean, at as isize, opening as isize + 1)?;
    while brace >= 0 {
        if lp.search(&header_before(clean, brace)?, 0).is_some() { return Some(true); }
        brace = enclosing_block(clean, brace, opening as isize + 1)?;
    }
    Some(false)
}

fn statements_before(clean: &[char], at: usize, opening: usize) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let mut end = (rfind_nl(clean, opening, at) + 1) as usize;
    let bad = re(r"[{}:?]|\b(?:if|for|while|do|goto|return|break|continue|case|default)\b");
    while spans.len() < 4 {
        if end == 0 { break; } // `end - 1` would wrap to the last character in Python; the line is empty then
        let start = (rfind_nl(clean, opening, end - 1) + 1) as usize;
        let line = strip(slice(clean, start, end));
        if line.last() != Some(&';') || line.iter().filter(|&&c| c == ';').count() != 1 || bad.search(line, 0).is_some() { break; }
        spans.push((start, end));
        end = start;
    }
    spans
}

fn risen(clean: &[char], part: &View, copy_start: usize, source_name: &[char]) -> Vec<(usize, usize, usize)> {
    let lines = statements_before(clean, copy_start, part.opening);
    if lines.len() < 2 { return vec![]; }
    let (start, end) = lines[0];
    let s = g(source_name);
    let assign_re = cs(&format!(r"\s*{s}\s*=(?!=)\s*([^;]*);\s*"));
    let Some(assign) = fullmatch(&[&assign_re], 0, slice(clean, start, end)) else { return vec![] };
    let seg = slice(clean, start, end);
    let expr = group(seg, &assign, 1).to_vec();
    let plain = cs(&format!(r"(?:{IDENT}|{NUMBER_}|[\s+\-&|^~]|<<|>>)+"));
    if fullmatch(&[&plain], 0, &expr).is_none() { return vec![]; }
    let blanked = sub(&re(&format!(r"\b{NUMBER_}\b")), &expr, &cs(" "));
    let reads: BTreeSet<Text> = re(&format!(r"\b{IDENT}\b")).find_all(&blanked).iter().map(|m| group(&blanked, m, 0).to_vec()).collect();
    for n in &reads {
        let n = g(n);
        if !local(clean, part, start, &cs(&n)) && re(&format!(r"\b{n}\b")).search(&clean[..part.opening], 0).is_none() { return vec![]; }
    }
    let mut results = vec![];
    for &(above, above_end) in lines[1..].iter().take(2) {
        let line = slice(clean, above, above_end);
        let touched = reads.iter().any(|n| {
            let n = g(n);
            re(&format!(r"(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--|(?:[+\-*/%&|^]|<<|>>)?=(?!=))|(?&)\s*{n}\b")).search(line, 0).is_some()
        });
        if re(&format!(r"\b{s}\b")).search(line, 0).is_some() || touched { break; }
        results.push((above, start, end));
    }
    results
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(Text, Text)> = vec![];
    let copy_re = re_m(&format!(r"^[ \t]*({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*;"));
    let if_re = re(r"\bif\s*\(");
    let zero_re = re_m(&format!(r"^[ \t]*(?:\(?\*)?{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\][;]*\])+[ \t]*=[ \t]*(0)[ \t]*;"));
    let family = cs("branch_copy_zero_chain");
    for hit in finditer(&copy_re, clean, part.opening, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let copy = group(clean, &hit, 1).to_vec();
        let origin = group(clean, &hit, 2).to_vec();
        let (c, o) = (g(&copy), g(&origin));
        if copy == origin || !local(clean, &part, hs, &copy) || !local(clean, &part, hs, &origin) { continue; }
        if re(&format!(r"(?&)\s*(?:{c}|{o})\b|\bvolatile\b[^;]*\b(?:{c}|{o})\b")).search(slice(clean, part.opening, part.end), 0).is_some() { continue; }
        if re(&format!(r"\b{o}\s*=(?!=)")).search(slice(clean, part.opening, hs), 0).is_none() || in_loop(clean, part.opening, hs)? { continue; }
        let block = enclosing_block(clean, hs as isize, part.opening as isize)?;
        for guard in finditer(&if_re, clean, he, part.end) {
            let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
            if enclosing_block(clean, gs as isize, part.opening as isize)? != block { continue; }
            let condition = close(clean, ge - 1, '(', ')');
            let brace = condition.and_then(|c| clean[c..].iter().position(|&x| x == '{').map(|p| p + c));
            let (Some(condition), Some(brace)) = (condition, brace) else { continue };
            if !strip(&clean[condition..brace]).is_empty() { continue; }
            let Some(end) = close(clean, brace, '{', '}') else { continue };
            let between = slice(clean, he, gs);
            if re(&format!(r"\b{c}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)|\b{o}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)")).search(between, 0).is_some() { break; }
            let body = slice(clean, brace, end);
            let reads = finditer(&re(&format!(r"\b{c}\b")), body, 0, body.len());
            if reads.is_empty() || re(&format!(r"\b(?:{c}|{o})\s*=(?!=)|\b(?:goto|for|while|do)\b")).search(body, 0).is_some() { continue; }
            let Some(zero) = zero_re.search(body, reads.last().unwrap()[1].unwrap()) else { continue };
            let after = slice(clean, end, part.end);
            if re(&format!(r"\b{o}\b")).search(after, 0).is_none() { continue; }
            if let Some(later) = re(&format!(r"\b{c}\b")).search(after, 0) {
                if re(r"\s*=(?!=)").match_at(slice(clean, end + later[1].unwrap(), clean.len()), 0).is_none() { continue; }
                let head = &clean[..end + later[0].unwrap()];
                let mut h = head.len();
                while h > 0 && py_isspace(head[h - 1]) { h -= 1; }
                if h > 0 && !";{}".contains(head[h - 1]) { continue; }
            }
            let at = brace + zero[2].unwrap();
            let mut text = copy.clone();
            text.extend(cs(" = "));
            let chain: Edit = (at, at, text);
            for (above, start, stop) in risen(clean, &part, hs, &copy_source(clean, &hit)) {
                result.push((family.clone(), edit(source, &[(above, above, source[start..stop].to_vec()), (start, stop, vec![]), chain.clone()])));
            }
            result.push((family.clone(), edit(source, &[chain])));
            break;
        }
        if result.len() >= LIMIT { break; }
    }
    result.truncate(LIMIT);
    Some(result)
}

fn copy_source(clean: &[char], hit: &[Option<usize>]) -> Text { group(clean, hit, 2).to_vec() }

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_copy_zero_chain.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
