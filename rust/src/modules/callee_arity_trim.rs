//! callee_arity_trim.py: trailing call arguments a callee's matched definition does not take, dropped.
//! Public: [`variants`]`(source, name, callees)` (`callees` defaults to the empty text). Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::split_args;
use super::pattern_repairs::{finditer, group, re, re_m, slice, splice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "callee_arity_trim";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_arguments(text)`: `(start, end)` of each top-level argument inside a call's parentheses.
pub fn arguments(text: &[char]) -> Vec<(usize, usize)> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (index, &c) in text.iter().enumerate() {
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == ',' && depth == 0 {
            out.push((start, index));
            start = index + 1;
        }
    }
    if !strip(text).is_empty() {
        out.push((start, text.len()));
    }
    out
}

/// `_params(text)`.
fn params(text: &[char]) -> Vec<Text> {
    let text = strip(text);
    if text.is_empty() || text == cs("void").as_slice() {
        return vec![];
    }
    split_args(text).into_iter().map(|(a, b)| strip(&text[a..b]).to_vec()).collect()
}

/// `_definition(callees, callee)`: the parameter list of the callee's one matched definition, or `None`.
fn definition(callees: &[char], callee: &[char]) -> Option<Vec<Text>> {
    let clean = blank(callees);
    let hits = finditer(&re(&format!(r"(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*{{", e(callee))), &clean, 0, clean.len());
    if hits.len() == 1 {
        Some(params(group(&clean, &hits[0], 1)))
    } else {
        None
    }
}

fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort();
    ordered.reverse();
    splice(source.to_vec(), &ordered)
}

fn prototypes(clean: &[char], span: (usize, usize), callee: &[char], count: usize) -> Vec<Edit> {
    let mut edits = vec![];
    let pat = re_m(&format!(r"^[^\n;{{}}#]*?(?<![\w.>]){}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*;", e(callee)));
    for hit in finditer(&pat, clean, 0, clean.len()) {
        if span.0 <= hit[0].unwrap() && hit[0].unwrap() < span.1 {
            continue;
        }
        let inner = group(clean, &hit, 1);
        let ps = arguments(inner);
        let s = strip(inner);
        if s.is_empty() || s == cs("void").as_slice() || ps.len() <= count || super::pattern_repairs::contains(inner, "...") {
            continue;
        }
        let text = if count > 0 { slice(inner, 0, ps[count - 1].1).to_vec() } else { cs("void") };
        edits.push((hit[2].unwrap(), hit[3].unwrap(), text));
    }
    edits
}

/// `variants(source, name, callees='')`.
pub fn variants(source: &[char], name: &[char], callees: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if callees.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let head = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*{{", e(name))).search(slice(&clean, span.0, span.1), 0);
    let Some(head) = head else { return vec![] };
    let opening = span.0 + head[1].unwrap() - 1;
    let mut per: Vec<(Text, Vec<Edit>)> = vec![];
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let dropped_ok = re(&format!(r"(?:{IDENT}|-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*)\Z"));
    for hit in finditer(&call, &clean, 0, span.1) {
        let callee = group(&clean, &hit, 1);
        if hit[0].unwrap() < opening || ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == cs(k).as_slice()) {
            continue;
        }
        let Some(ps) = definition(callees, callee) else { continue };
        let real = ps.iter().filter(|p| !strip(p).is_empty() && strip(p) != cs("void").as_slice()).count();
        let count = if real == 0 { 0 } else { ps.len() };
        let hend = hit[1].unwrap();
        let (mut depth, mut close) = (0i64, None);
        for index in hend - 1..span.1 {
            depth += (clean[index] == '(') as i64 - (clean[index] == ')') as i64;
            if depth == 0 {
                close = Some(index);
                break;
            }
        }
        let Some(close) = close else { continue };
        let inner = slice(&clean, hend, close);
        let args = arguments(inner);
        if args.len() <= count {
            continue;
        }
        if !args[count..].iter().all(|&(a, b)| dropped_ok.match_at(strip(&inner[a..b]), 0).is_some()) {
            continue;
        }
        let cut = hend + if count > 0 { args[count - 1].1 } else { 0 };
        if !per.iter().any(|(k, _)| k == callee) {
            per.push((callee.to_vec(), prototypes(&clean, span, callee, count)));
        }
        per.iter_mut().find(|(k, _)| k == callee).unwrap().1.push((cut, close, vec![]));
    }
    let mut out = vec![];
    let all: Vec<Edit> = per.iter().flat_map(|(_, s)| s.iter().cloned()).collect();
    if per.len() > 1 {
        out.push((FAMILY.to_string(), apply(source, &all)));
    }
    for (_, sites) in &per {
        out.push((FAMILY.to_string(), apply(source, sites)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_arity_trim.variants" => {
            let callees = a.get(2).map_or(vec![], |c| text(c));
            let r = variants(&text(a[0]), &text(a[1]), &callees);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
