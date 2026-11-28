//! for_init_to_declaration.py: a loop counter's start written in its declaration, shared by the loops of the arms that count with it.
//! `variants(source, name)`.
use super::integer_repair_support::{address_taken, edit, view, INTEGER, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, group, re, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "for_init_to_declaration";
const LIMIT: usize = 8;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn count(body: &[char], ch: char, at: usize) -> i64 {
    body[..at.min(body.len())].iter().filter(|&&c| c == ch).count() as i64
}

struct Loop {
    start: usize,
    end: usize,
    init_start: usize,
    init_end: usize,
    value: Text,
}

/// `_loops(body, local)`: `None` is Python's `return []` (the answer is "no loops", not "keep the Python").
fn loops(body: &[char], local: &[char]) -> Vec<Loop> {
    let mut found = vec![];
    let init = re(&format!(r"\s*(?P<init>{}\s*=\s*(?P<value>-?{NUMBER}))\s*;", st(&escape(local))));
    let (gi, gv) = (init.names["init"], init.names["value"]);
    for hit in re(r"\bfor\s*\(").find_all(body) {
        let hend = hit[1].unwrap();
        let Some(m) = init.match_at(body, hend) else { continue };
        let Some(after) = close_paren(body, hend - 1) else { return vec![] };
        let opened = re(r"\s*\{").match_at(body, after);
        let end = opened.and_then(|o| close(body, o[1].unwrap() - 1, '{', '}'));
        let Some(end) = end else { return vec![] };
        let (a, b) = span(&m, gi);
        found.push(Loop { start: hit[0].unwrap(), end, init_start: a, init_end: b, value: group(body, &m, gv).to_vec() });
    }
    found
}

type Arms = Vec<((usize, usize), (usize, usize))>;

/// `_if(body, at)`: `Some((then, else_or_none))`, `None` when an arm has no braces.
fn if_at(body: &[char], at: usize) -> Option<((usize, usize), Option<(usize, usize)>)> {
    let head = re(r"if\s*\(").match_at(body, at);
    let after = head.and_then(|h| close_paren(body, h[1].unwrap() - 1)).filter(|&x| x != 0);
    let opened = after.and_then(|a| re(r"\s*\{").match_at(body, a));
    let end = opened.as_ref().and_then(|o| close(body, o[1].unwrap() - 1, '{', '}'))?;
    let then = (opened.unwrap()[1].unwrap() - 1, end);
    let Some(other) = re(r"\s*else\b\s*").match_at(body, end) else { return Some((then, None)) };
    let oe = other[1].unwrap();
    if body.get(oe) == Some(&'{') {
        let stop = close(body, oe, '{', '}').filter(|&x| x != 0)?;
        return Some((then, Some((oe, stop))));
    }
    let inner = if_at(body, oe)?;
    Some((then, Some((oe, inner.1.unwrap_or(inner.0).1))))
}

fn arms(body: &[char]) -> Arms {
    let mut pairs = vec![];
    for hit in re(r"\bif\s*\(").find_all(body) {
        if let Some((t, Some(e))) = if_at(body, hit[0].unwrap()) {
            pairs.push((t, e));
        }
    }
    pairs
}

fn separate(body: &[char], loops: &[Loop]) -> bool {
    for hit in re(r"\b(?:for|while)\s*\(|\bdo\s*\{").find_all(body) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let end = if body[hs] == 'd' && body.get(hs + 1) == Some(&'o') {
            close(body, he - 1, '{', '}')
        } else {
            let after = close_paren(body, he - 1);
            match after.filter(|&x| x != 0).and_then(|a| re(r"\s*\{").match_at(body, a)) {
                Some(o) => close(body, o[1].unwrap() - 1, '{', '}'),
                None => after,
            }
        };
        if let Some(end) = end {
            if loops.iter().any(|l| hs < l.start && l.start < end) {
                return false;
            }
        }
    }
    let arms = arms(body);
    let starts: Vec<usize> = loops.iter().map(|l| l.start).collect();
    for (index, &x) in starts.iter().enumerate() {
        for &y in &starts[index + 1..] {
            if !arms.iter().any(|(a, b)| a.0 <= x && x < a.1 && b.0 <= y && y < b.1) {
                return false;
            }
        }
    }
    true
}

fn after_last_initialised(body: &[char], after: usize) -> Option<usize> {
    let declaration = re(&format!(r"\s*(?:{INTEGER}|f32|f64|float|double)\s+\**\s*[A-Za-z_]\w*\s*(?P<init>=[^;{{}}]*)?;"));
    let gi = declaration.names["init"];
    let (mut found, mut at) = (None, after);
    loop {
        let Some(hit) = declaration.match_at(body, at) else { return found };
        at = hit[1].unwrap();
        if hit.get(2 * gi).copied().flatten().is_some() && hit[2 * gi + 1].unwrap() > hit[2 * gi].unwrap() {
            found = Some(at);
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = &part.clean[part.opening..part.end];
    if re(r"\b(?:goto|switch)\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut out: Vec<(Text, Text)> = vec![];
    let decl_re = re(&format!(r"(?<=[;{{}}])\n(?P<indent>[ \t]*)(?P<type>{INTEGER})\s+(?P<name>[A-Za-z_]\w*)\s*;"));
    let (gindent, gtype, gname) = (decl_re.names["indent"], decl_re.names["type"], decl_re.names["name"]);
    for decl in decl_re.find_all(body) {
        let local = group(body, &decl, gname).to_vec();
        let (type_start, _) = span(&decl, gtype);
        if count(body, '{', type_start) - count(body, '}', type_start) != 1 || address_taken(body, &local) {
            continue;
        }
        let ls = loops(body, &local);
        if ls.is_empty() {
            continue;
        }
        let mut values: Vec<&Text> = vec![];
        for l in &ls {
            if !values.contains(&&l.value) {
                values.push(&l.value);
            }
        }
        if values.len() != 1 || !separate(body, &ls) {
            continue;
        }
        let spans: Vec<(usize, usize)> = ls.iter().map(|l| (l.start, l.end)).collect();
        let last = spans.iter().map(|s| s.1).max().unwrap();
        let name_start = span(&decl, gname).0;
        let pat = re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(&local))));
        let others: Vec<usize> = pat
            .find_all(body)
            .iter()
            .map(|h| h[0].unwrap())
            .filter(|&s| s != name_start && !spans.iter().any(|&(a, b)| a <= s && s < b))
            .collect();
        if others.iter().any(|&at| at < last) {
            continue;
        }
        let cleared: Vec<Edit> = ls.iter().map(|l| (part.opening + l.init_start, part.opening + l.init_end, vec![])).collect();
        let value = values[0];
        let initialised = cs(&format!("{} {} = {};", st(group(body, &decl, gtype)), st(&local), st(value)));
        let (d0, d1) = span(&decl, 0);
        let mut first = cleared.clone();
        first.push((part.opening + type_start, part.opening + d1, initialised.clone()));
        out.push((cs(FAMILY), edit(source, &first)));
        if let Some(below) = after_last_initialised(body, d1) {
            let mut second = cleared.clone();
            second.push((part.opening + d0, part.opening + d1, vec![]));
            let mut ins = cs(&format!("\n{}", st(group(body, &decl, gindent))));
            ins.extend_from_slice(&initialised);
            second.push((part.opening + below, part.opening + below, ins));
            out.push((cs(FAMILY), edit(source, &second)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "for_init_to_declaration.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
