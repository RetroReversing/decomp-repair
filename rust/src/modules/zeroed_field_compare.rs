//! zeroed_field_compare.py: a zero test of a limit written as the comparison with the counter that was just cleared.
//! Complete for every argument of `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, lstrip, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "zeroed_field_compare";
const LIMIT: usize = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const CASTS: &str = r"(?:\(\s*[su](?:8|16|32)\s*\)\s*)?";
const ORDERED: &str = r"(?<![<>=\-])(?:<=|>=|<|>)(?![<>=])";
const FIELD: &str = r"M2C_FIELD\(\s*([^,()]+?)\s*,\s*([su](?:8|16|32))\s*\*\s*,\s*([^,()]+?)\s*\)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn plain() -> String {
    format!(r"{IDENT}(?:(?:->|\.){IDENT}|\[\w+\])+")
}

fn grp<'a>(t: &'a [char], m: &[Option<usize>], n: usize) -> &'a [char] {
    &t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()]
}

fn fm(pat: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pat)], flags, t)
}

/// `re.sub(pattern, '', text)`.
fn delete(r: &Regex, t: &[char]) -> Text {
    let (mut out, mut last) = (vec![], 0);
    for m in r.find_all(t) {
        out.extend_from_slice(&t[last..m[0].unwrap()]);
        last = m[1].unwrap();
    }
    out.extend_from_slice(&t[last..]);
    out
}

fn read(lvalue: &[char]) -> Text {
    let Some(f) = fm(FIELD, 0, lvalue) else { return lvalue.to_vec() };
    let ty = st(grp(lvalue, &f, 2));
    let width = &ty[1..];
    let kind = if width != "32" { format!("u{width}") } else { ty.clone() };
    let field = format!("M2C_FIELD({}, {kind} *, {})", st(grp(lvalue, &f, 1)), st(grp(lvalue, &f, 3)));
    cs(&if width == "8" { format!("(u8) {field}") } else { field })
}

fn same_place(a: &[char], b: &[char]) -> bool {
    let fr = re(FIELD);
    if let (Some(one), Some(two)) = (fr.search(a, 0), fr.search(b, 0)) {
        return (grp(a, &one, 1), grp(a, &one, 3)) == (grp(b, &two, 1), grp(b, &two, 3));
    }
    let r = re(&format!(r"\s+|^{CASTS}"));
    delete(&r, a) == delete(&r, b)
}

fn unsigned(operand: &[char], source: &[char]) -> bool {
    if re(r"\(\s*u(?:8|16|32)\s*\)").match_at(operand, 0).is_some() {
        return true;
    }
    let bare = delete(&re(&format!("^{CASTS}")), operand);
    if re(r"\(\s*s").match_at(operand, 0).is_some() {
        return false;
    }
    if let Some(f) = fm(FIELD, 0, &bare) {
        return grp(&bare, &f, 2)[0] == 'u';
    }
    if fm(&plain(), 0, &bare).is_none() {
        return false;
    }
    let declared: Vec<Text> = if bare.last() == Some(&']') {
        let upto = bare.iter().position(|&c| c == '[').unwrap();
        let head = &bare[..upto];
        let seg = head.split(|&c| c == '.').last().unwrap();
        let seg = split_arrow(seg).last().unwrap().clone();
        let array = st(&escape(&seg));
        let r = re(&format!(r"(?<![\w])([A-Za-z_]\w*)\s+{array}\s*\["));
        r.find_all(source).iter().map(|m| grp(source, m, 1).to_vec()).collect()
    } else {
        let mut parts: Vec<Text> = vec![];
        for piece in split_arrow(&bare) {
            parts.extend(piece.split(|&c| c == '.').map(|p| p.to_vec()));
        }
        let member = st(&escape(parts.last().unwrap()));
        let r = re(&format!(r"(?<![\w])([A-Za-z_]\w*)\s+{member}\s*(?:\[[^\]]*\])?\s*;"));
        r.find_all(source).iter().map(|m| grp(source, m, 1).to_vec()).collect()
    };
    !declared.is_empty() && declared.iter().all(|k| ["u8", "u16", "u32"].contains(&st(k).as_str()))
}

fn split_arrow(t: &[char]) -> Vec<Text> {
    let (mut out, mut cur, mut i) = (vec![], vec![], 0);
    while i < t.len() {
        if t[i] == '-' && t.get(i + 1) == Some(&'>') {
            out.push(std::mem::take(&mut cur));
            i += 2;
        } else {
            cur.push(t[i]);
            i += 1;
        }
    }
    out.push(cur);
    out
}

fn terms(condition: &[char]) -> Vec<(usize, usize)> {
    let (mut depth, mut start, mut out) = (0i64, 0usize, vec![]);
    for t in re(r"\(|\)|&&|\|\|").find_all(condition) {
        let (a, b) = (t[0].unwrap(), t[1].unwrap());
        if condition[a] == '(' {
            depth += 1;
        } else if condition[a] == ')' {
            depth -= 1;
        } else if depth == 0 {
            out.push((start, a));
            start = b;
        }
    }
    out.push((start, condition.len()));
    out
}

fn stripped(text: &[char], mut start: usize, mut end: usize) -> (usize, usize) {
    loop {
        while start < end && py_isspace(text[start]) { start += 1; }
        while end > start && py_isspace(text[end - 1]) { end -= 1; }
        if start < end && text[start] == '(' && close(text, start, '(', ')') == Some(end) {
            start += 1;
            end -= 1;
            continue;
        }
        return (start, end);
    }
}

fn zero_test(term: &[char]) -> Option<(Text, &'static str)> {
    if let Some(f) = fm(r"(.+?)\s*(==|!=)\s*0[Uu]?", DOTALL, term) {
        return Some((grp(term, &f, 1).to_vec(), if grp(term, &f, 2) == cs("==") { ">=" } else { "<" }));
    }
    fm(r"!\s*(?!=)(.+)", DOTALL, term).map(|f| (grp(term, &f, 1).to_vec(), ">="))
}

struct Link {
    cleared: Vec<Text>,
    start: usize,
    stop: usize,
}

fn chains(clean: &[char], opening: usize, end: usize) -> Vec<Vec<Link>> {
    let store_re = re(&format!(r"\s*(M2C_FIELD\([^;=]*?\)|{})\s*=\s*0[Uu]?\s*;", plain()));
    let guard_re = re(r"\s*if\s*\(");
    let body_re = re(r"\s*(?:return\b[^;{}]*;|\{\s*return\b[^;{}]*;\s*\})");
    let bounded = &clean[..end.min(clean.len())];
    let lead = re(r"[;{}]\s*\Z");
    let mut out = vec![];
    let mut done: Vec<usize> = vec![];
    for first in super::pattern_repairs::finditer(&store_re, clean, opening, end) {
        let fs = first[0].unwrap();
        // clean[opening:first.start() + 1].rstrip(' \t\n') or '{'
        let mut head: Text = slice(clean, opening, fs + 1).to_vec();
        while matches!(head.last(), Some(' ' | '\t' | '\n')) { head.pop(); }
        if head.is_empty() { head = cs("{"); }
        if done.contains(&fs) || lead.search(&head, 0).is_none() {
            continue;
        }
        let (mut cleared, mut at, mut chain): (Vec<Text>, usize, Vec<Link>) = (vec![], fs, vec![]);
        loop {
            if let Some(store) = store_re.match_at(bounded, at) {
                done.push(store[0].unwrap());
                cleared.push(grp(clean, &store, 1).to_vec());
                at = store[1].unwrap();
                continue;
            }
            let guard = guard_re.match_at(bounded, at);
            let Some(guard) = guard.filter(|_| !cleared.is_empty()) else { break };
            let gend = guard[1].unwrap();
            let Some(stop) = close(clean, gend - 1, '(', ')').filter(|&s| s != 0) else { break };
            chain.push(Link { cleared: cleared.clone(), start: gend, stop: stop - 1 });
            let body = body_re.match_at(bounded, stop);
            let Some(body) = body else { break };
            if re(r"\s*else\b").match_at(slice(clean, body[1].unwrap(), end), 0).is_some() {
                break;
            }
            at = body[1].unwrap();
        }
        if !chain.is_empty() {
            out.push(chain);
        }
    }
    out
}

/// `variants(source, name)`: `[(family, text), ...]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let ordered_re = re(ORDERED);
    let mut out: Vec<Text> = vec![];
    for chain in chains(&clean, opening + 1, end - 1) {
        struct Part {
            cleared: Vec<Text>,
            start: usize,
            condition: Text,
            spans: Vec<(usize, usize)>,
        }
        let split: Vec<Part> = chain
            .iter()
            .map(|l| {
                let condition = slice(&clean, l.start, l.stop).to_vec();
                let spans = terms(&condition).into_iter().map(|(a, b)| stripped(&condition, a, b)).collect();
                Part { cleared: l.cleared.clone(), start: l.start, condition, spans }
            })
            .collect();
        let mut ordered: Vec<Text> = vec![];
        for p in &split {
            for &(a, b) in &p.spans {
                let term = slice(&p.condition, a, b);
                if ordered_re.search(term, 0).is_none() {
                    continue;
                }
                let mut sides: Vec<Text> = vec![];
                let mut last = 0;
                for m in ordered_re.find_all(term) {
                    sides.push(term[last..m[0].unwrap()].to_vec());
                    last = m[1].unwrap();
                }
                sides.push(term[last..].to_vec());
                for x in &p.cleared {
                    if sides.iter().any(|side| same_place(x, strip(side))) {
                        ordered.push(x.clone());
                    }
                }
            }
        }
        if ordered.is_empty() {
            continue;
        }
        for p in &split {
            let mut fresh: Vec<&Text> = p.cleared.iter().rev().filter(|x| !ordered.contains(x)).collect();
            fresh.extend(p.cleared.iter().rev().filter(|x| ordered.contains(x)));
            for &(a, b) in &p.spans {
                let Some((operand0, op)) = zero_test(slice(&p.condition, a, b)) else { continue };
                let mut operand = strip(&operand0).to_vec();
                while operand.first() == Some(&'(') && close(&operand, 0, '(', ')') == Some(operand.len()) {
                    operand = strip(&operand[1..operand.len() - 1]).to_vec();
                }
                let before = delete(&re(r"\bM2C_FIELD\b"), slice(&p.condition, 0, b));
                if re(&format!(r"(?<![\w]){IDENT}\s*\(")).search(&before, 0).is_some() || !unsigned(&operand, &clean) {
                    continue;
                }
                if p.cleared.iter().any(|x| same_place(x, &operand)) {
                    continue;
                }
                for counter in &fresh {
                    let mut child = source[..(p.start + a).min(source.len())].to_vec();
                    child.extend(read(counter));
                    child.push(' ');
                    child.extend(cs(op));
                    child.push(' ');
                    child.extend_from_slice(&operand);
                    child.extend_from_slice(slice_from(source, p.start + b));
                    if !out.contains(&child) {
                        out.push(child);
                    }
                    if out.len() >= LIMIT {
                        return out.into_iter().map(|t| (cs(FAMILY), t)).collect();
                    }
                }
            }
        }
    }
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zeroed_field_compare.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = lstrip; }
