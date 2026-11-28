//! debug_boundary_repairs.py: token-preserving statement boundaries for debug-sensitive legacy scheduling.
use super::csource::sub_with;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from};
use super::cs;

const FAMILY: &str = "debug_statement_boundary";
const LIMIT: usize = 12;
const MAX_BOUNDARIES: usize = 512;

fn has_line_directive(text: &[char]) -> bool {
    re_m(r"\b__LINE__\b|^\s*#\s*(?:line\b|\d)").search(text, 0).is_some()
}

/// `variants(source, name, flags=(), header='', *, offset=0, limit=LIMIT)` (`limit` `None` is unbounded). `None`:
/// Python raises `ValueError` (a negative `offset`, a `limit` below one).
pub fn variants(source: &[char], name: &[char], flags: &[Vec<char>], header: &[char], offset: i64, limit: Option<i64>) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if offset < 0 || matches!(limit, Some(l) if l < 1) {
        return None;
    }
    let mut both = header.to_vec();
    both.push('\n');
    both.extend_from_slice(source);
    if has_line_directive(&both) {
        return Some(vec![]);
    }
    let flag_re = re(r"-g(?:[0-3]|gdb[0-3]?)?\Z");
    let debug: Vec<&Vec<char>> = flags.iter().filter(|f| flag_re.match_at(f, 0).is_some()).collect();
    let Some(last) = debug.last() else { return Some(vec![]) };
    let ls: String = last.iter().collect();
    if ls == "-g0" || ls == "-ggdb0" {
        return Some(vec![]);
    }
    let mut part = view(source, name);
    if part.is_none() {
        let masked = sub_with(&re_m(r"^[ \t]*#.*$"), source, |_, m| vec![' '; m[1].unwrap() - m[0].unwrap()]);
        part = view(&masked, name);
    }
    let Some(part) = part else { return Some(vec![]) };
    let mut boundaries: Vec<(bool, usize, usize, bool)> = vec![];
    let arith = re(r"/|>>|<<");
    let mut depth = 0i64;
    let hi = part.end.saturating_sub(1);
    let mut pos = part.opening + 1;
    while pos < hi {
        let c = part.clean[pos];
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c != ';' || depth != 0 {
            pos += 1;
            continue;
        }
        let rest = slice_from(source, pos + 1);
        let n = rest.iter().take_while(|&&c| matches!(c, ' ' | '\t' | '\r' | '\n')).count();
        let stop = pos + 1 + n;
        let next = part.clean.get(stop);
        if stop >= hi || next.is_none() || next == Some(&'#') {
            pos += 1;
            continue;
        }
        let newline = rest[..n].contains(&'\n');
        let prefix = slice(&part.clean, (part.opening + 1).max(pos.saturating_sub(100)), pos);
        let arithmetic = arith.search(prefix, 0).is_some();
        boundaries.push((!arithmetic, pos + 1, stop, newline));
        pos += 1;
    }
    boundaries.sort_by_key(|b| (b.0, b.1, b.2));
    boundaries.truncate(MAX_BOUNDARIES);
    let stop_at = match limit {
        None => boundaries.len(),
        Some(l) => (offset + l) as usize,
    };
    let mut result = vec![];
    let from = (offset as usize).min(boundaries.len());
    let to = stop_at.min(boundaries.len());
    if from < to {
        for &(_, start, stop, newline) in &boundaries[from..to] {
            let rep = vec![if newline { ' ' } else { '\n' }];
            result.push((cs(FAMILY), edit(source, &[(start, stop, rep)])));
        }
    }
    Some(result)
}

/// `call_pairs(source, name, header)`: the sources with two adjacent standalone calls joined on one line.
pub fn call_pairs(source: &[char], name: &[char], header: &[char]) -> Vec<Vec<char>> {
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    if re_m(r"\b__LINE__\b|^\s*#\s*(?:line\b|\d)|\\\n").search(&text, 0).is_some() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let macros: std::collections::BTreeSet<Vec<char>> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"))
        .find_all(&text)
        .iter()
        .map(|m| group(&text, m, 1).to_vec())
        .collect();
    let ident = re(IDENT);
    if part.clean.contains(&'#') || ident.find_all(&part.clean).iter().any(|m| macros.contains(group(&part.clean, m, 0))) {
        return vec![];
    }
    let mut result = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let call = re(&format!(r"(?<=[;{{}}])\s*{IDENT}\s*\("));
    let tail_re = re(&format!(r";([ \t\r\n]+){IDENT}\s*\("));
    let semi = re(r"\s*;");
    for hit in finditer(&call, region, 0, region.len()) {
        let opening = part.opening + hit[1].unwrap() - 1;
        let Some(ending) = close_paren(&part.clean, opening) else { continue };
        let Some(tail) = tail_re.match_at(slice_from(source, ending), 0) else { continue };
        let gap = group(slice_from(source, ending), &tail, 1);
        if !gap.contains(&'\n') {
            continue;
        }
        let second = ending + tail[1].unwrap() - 1;
        let Some(second_end) = close_paren(&part.clean, second) else { continue };
        if semi.match_at(slice_from(&part.clean, second_end), 0).is_none() {
            continue;
        }
        let (a, b) = (ending + 1, ending + 1 + gap.len());
        result.push(edit(source, &[(a, b, vec![' '])]));
        if result.len() == 4 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "debug_boundary_repairs.variants" => {
            let flags: Vec<Vec<char>> = items(a[2]).iter().map(|x| text(x)).collect();
            let limit = if a[5] == "none" { None } else { Some(int(a[5]) as i64) };
            Some(match variants(&text(a[0]), &text(a[1]), &flags, &text(a[3]), int(a[4]) as i64, limit) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            })
        }
        "debug_boundary_repairs.call_pairs" => {
            let v = call_pairs(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |t| s(t)))
        }
        _ => None,
    }
}
