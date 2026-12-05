//! returns_to_result_local.py: every leaf `return V;` of an `if` tree written into one result local, returned once.
use super::c_scan::close;
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;

const FAMILY: &str = "returns_to_result_local";
const LEAST: usize = 3;

fn skip(clean: &[char], mut at: usize, hi: usize) -> usize {
    while at < hi && crate::scan::py_isspace(clean[at]) { at += 1; }
    at
}

fn matches_at(re: &Regex, clean: &[char], at: usize) -> bool { at <= clean.len() && re.match_at(clean, at).is_some() }

fn c(clean: &[char], open: usize, l: char, r: char) -> isize {
    close(clean, open as isize, &[l], &[r]).unwrap_or(-1)
}

/// (end, always returns) of the statement at `at`, adding the spans of its tail returns to `returns`; None for a
/// statement this does not read.
fn statement(clean: &[char], at: usize, hi: usize, returns: &mut Vec<(usize, usize)>) -> Option<(usize, bool)> {
    let if_re = rx(&[&cs(r"if\b")], 0);
    let else_re = rx(&[&cs(r"\s*else\b")], 0);
    let kw_re = rx(&[&cs(r"(?:for|while|do|switch|case|default|goto|break|continue)\b")], 0);
    let ret_re = rx(&[&cs(r"return\b")], 0);
    let label_re = rx(&[&cs(r"[A-Za-z_]\w*\s*:")], 0);
    let at = skip(clean, at, hi);
    if at < clean.len() && clean[at] == '{' {
        let tail = c(clean, at, '{', '}');
        if tail < 0 { return None; }
        let tail = tail as usize;
        let mut at = skip(clean, at + 1, tail);
        let mut done = false;
        while at < tail {
            if done { return None; }
            let mut found = vec![];
            let (end, d) = statement(clean, at, tail, &mut found)?;
            done = d;
            if !found.is_empty() && !done { return None; }
            returns.extend(found);
            at = skip(clean, end, tail);
        }
        return Some((tail + 1, done));
    }
    if matches_at(&if_re, clean, at) {
        let opening = clean[at.min(hi)..hi].iter().position(|ch| *ch == '(').map(|p| at.min(hi) + p);
        let condition = match opening { Some(o) => c(clean, o, '(', ')'), None => -1 };
        if condition < 0 { return None; }
        let (end, first) = statement(clean, condition as usize + 1, hi, returns)?;
        let other = if end <= hi { else_re.match_at(&clean[..hi], end) } else { None };
        let other = match other {
            None => return Some((end, false)),
            Some(o) => o,
        };
        let (end, second) = statement(clean, other[1].unwrap(), hi, returns)?;
        return if first == second { Some((end, first && second)) } else { None };
    }
    if matches_at(&kw_re, clean, at) { return None; }
    let mut depth: i64 = 0;
    for end in at..hi {
        let ch = clean[end];
        depth += "([{".contains(ch) as i64 - ")]}".contains(ch) as i64;
        if ch == ';' && depth == 0 {
            if matches_at(&ret_re, clean, at) {
                returns.push((at, end + 1));
                return Some((end + 1, true));
            }
            return if !matches_at(&label_re, clean, at) { Some((end + 1, false)) } else { None };
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    if rx(&[&cs("__repair_result")], 0).search(source, 0).is_some() { return vec![]; }
    let clean = blank(source);
    let opening = match clean[span.0..span.1].iter().position(|ch| *ch == '{') { Some(p) => span.0 + p, None => return vec![] };
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0);
    let head = match head.search(&clean[..opening], span.0) { Some(h) => h, None => return vec![] };
    let prefix = &clean[span.0..head[0].unwrap()];
    let kind_re = rx(&[&cs(r"\b((?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*(?:\s*\*)*)\s*$")], 0);
    let kind = match kind_re.search(prefix, 0) { Some(k) => prefix[k[2].unwrap()..k[3].unwrap()].to_vec(), None => return vec![] };
    let ks: String = kind.iter().collect();
    if ["void", "float", "double", "f32", "f64"].contains(&ks.as_str()) { return vec![]; }
    let mut returns = vec![];
    let read = match statement(&clean, opening, span.1, &mut returns) { Some(r) => r, None => return vec![] };
    if !read.1 || returns.len() < LEAST { return vec![]; }
    let n = rx(&[&cs(r"\breturn\b")], 0).find_all(&clean[opening..read.0.min(clean.len())]).len();
    if returns.len() != n { return vec![]; }
    let values: Vec<Vec<char>> = returns.iter().map(|(a, b)| strip(&source[a + 6..b - 1]).to_vec()).collect();
    if values.iter().any(|v| v.is_empty()) { return vec![]; }
    let mut cut = read.0 - 1;
    while cut > 0 && crate::scan::py_isspace(source[cut - 1]) { cut -= 1; }
    let mut edited: Vec<char> = source[..cut].to_vec();
    edited.extend(cs("\n    return __repair_result;\n"));
    edited.extend_from_slice(&source[read.0 - 1..]);
    for ((a, b), v) in returns.iter().zip(&values).rev() {
        let mut t: Vec<char> = edited[..*a].to_vec();
        t.extend(cs("__repair_result = "));
        t.extend_from_slice(v);
        t.push(';');
        t.extend_from_slice(&edited[*b..]);
        edited = t;
    }
    let mut t: Vec<char> = edited[..opening + 1].to_vec();
    t.extend(cs("\n    "));
    t.extend_from_slice(&kind);
    t.extend(cs(" __repair_result;"));
    t.extend_from_slice(&edited[opening + 1..]);
    vec![(FAMILY.to_string(), t)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returns_to_result_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
