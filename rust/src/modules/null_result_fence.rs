//! null_result_fence.py: a pointer tested for NULL and returned on success, written through a result variable.
//! `ni`: a function body whose braces never close (`c_scan.close` is -1 and the slices wrap).
use super::c_scan::close as c_close;
use super::early_return_guard_block::negate;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 6;
const RESULT: &str = "__repair_result";
const DONE: &str = "__repair_done";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
fn cl(clean: &[char], at: usize, l: char, r: char) -> isize { c_close(clean, at as isize, &[l], &[r]).unwrap_or(-1) }
fn rfind_nl(t: &[char], hi: usize) -> usize {
    t[..hi.min(t.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

fn conjuncts(clean: &[char], start: usize, end: usize) -> Option<Vec<(usize, usize)>> {
    let (mut parts, mut depth, mut last) = (vec![], 0i64, start);
    let op = re(r"[()\[\]?]|&&|\|\|");
    for hit in finditer(&op, clean, start, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let t = &clean[hs..he];
        if t == ['('] || t == ['['] { depth += 1; }
        else if t == [')'] || t == [']'] { depth -= 1; }
        else if depth == 0 {
            if t != ['&', '&'] { return None; }
            parts.push((last, hs));
            last = he;
        }
    }
    parts.push((last, end));
    Some(parts)
}

fn definition_type(source: &[char], clean: &[char], opening: usize, name: &[char]) -> Option<Text> {
    let head_text = slice(clean, 0, opening);
    let head = finditer(&re(&format!(r"\b{}\s*\(", g(&escape(name)))), head_text, 0, head_text.len());
    let last = head.last()?[0].unwrap();
    let mut best: isize = -1;
    for mark in [';', '}', '\n'] {
        if let Some(p) = clean[..last].iter().rposition(|&c| c == mark) { best = best.max(p as isize); }
    }
    let start = (best + 1) as usize;
    let text = g(&source[start..last]).replace("static ", "");
    let kind = text.split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    if kind.is_empty() || kind == "void" { None } else { Some(cs(&kind)) }
}

struct Guard { start: usize, conditions: Vec<(usize, usize)>, opening: usize, closing: usize }

fn tail_re() -> Regex { re(r"\s*return\s+(NULL|0)\s*;\s*$") }

/// `Some(None)`: Python returns None (no usable guard).
fn find_guard(clean: &[char], lo: usize, hi: usize) -> Option<Option<Guard>> {
    let ifs = finditer(&re(r"(?<![\w.>])if\s*\("), clean, lo, hi);
    let open = re(r"\s*\{");
    let tail = tail_re();
    for f in ifs.iter().rev() {
        let paren = f[1].unwrap() - 1;
        let pe = cl(clean, paren, '(', ')');
        let block = if pe >= 0 { open.match_at(clean, pe as usize + 1) } else { None };
        let Some(block) = block else { continue };
        let opening = block[1].unwrap() - 1;
        let closing = cl(clean, opening, '{', '}');
        if closing < 0 || tail.match_at(slice(clean, closing as usize + 1, hi), 0).is_none() { continue; }
        let Some(conditions) = conjuncts(clean, paren + 1, pe as usize) else { return Some(None) };
        return Some(if conditions.is_empty() { None } else { Some(Guard { start: f[0].unwrap(), conditions, opening, closing: closing as usize }) });
    }
    Some(None)
}

fn bare(text: &[char]) -> Text {
    let mut t = text.to_vec();
    while t.first() == Some(&'(') && cl(&t, 0, '(', ')') == t.len() as isize - 1 { t = strip(&t[1..t.len() - 1]).to_vec(); }
    t
}

fn local_re() -> Regex { re_m(&format!(r"^[ \t]*(u8|s8)\s+({IDENT})\s*;")) }

fn build(source: &[char], part: &View, kind: &[char], guard: &Guard, pointer: &[char], temp: Option<&[char]>, hi: usize) -> Option<Text> {
    let (clean, start, opening, closing) = (&part.clean, guard.start, guard.opening, guard.closing);
    let indent = &source[rfind_nl(source, start)..start];
    let p = g(pointer);
    let region = slice(clean, opening, closing);
    let returns = finditer(&re(&format!(r"(?<![\w.>])return\s+{p}\s*;")), region, 0, region.len());
    let mut edits: Vec<Edit> = vec![];
    let store_re = re_m(r"^[ \t]*([^;{}\n]*(?:->|\.|\[)[^;{}\n]*?)\s*=\s*\(\s*(?:u8|s8)\s*\)\s*([^;{}\n]+);\s*\Z");
    for f in &returns {
        let (mut at, end) = (opening + f[0].unwrap(), opening + f[1].unwrap());
        let mut pad: Text = source[rfind_nl(source, at)..at].to_vec();
        if !strip(&pad).is_empty() { pad = indent.to_vec(); pad.extend(cs("    ")); }
        let mut text = cs(&format!("{RESULT} = {p};\n{}goto {DONE};", g(&pad)));
        if let Some(temp) = temp {
            let seg = slice(source, opening, at);
            let store = store_re.search(seg, 0);
            let usable = store.as_ref().map_or(false, |s| {
                let (a, b) = (g(group(seg, s, 1)), g(group(seg, s, 2)));
                !format!("{a}{b}").contains(&g(temp))
            });
            if usable {
                let s = store.unwrap();
                at = opening + s[2].unwrap();
                text = cs(&format!("{t} = {b};\n{pd}{RESULT} = {p};\n{pd}{a} = {t};\n{pd}goto {DONE};", t = g(temp), b = g(group(seg, &s, 2)),
                    pd = g(&pad), a = g(group(seg, &s, 1))));
            } else if returns.len() == 1 {
                return None;
            }
        }
        edits.push((at, end, text));
    }
    let (c0s, c0e) = guard.conditions[0];
    let first = strip(&source[c0s..c0e]);
    let ind = g(indent);
    let mut tests = String::new();
    for &(a, b) in &guard.conditions[1..] {
        let one = strip(&source[a..b]);
        tests.push_str(&format!("\n{ind}    if ({}) {{\n{ind}        return NULL;\n{ind}    }}", g(&negate(&bare(one)))));
    }
    edits.push((start, opening + 1, cs(&format!("do {{ {RESULT} = NULL; }} while (0);\n{ind}if ({}) {{{tests}", g(&bare(first))))));
    let rest = slice(clean, closing + 1, hi);
    let tail = tail_re().match_at(rest, 0)?;
    edits.push((closing + 1, closing + 1 + tail[1].unwrap(), cs(&format!("\n{DONE}:\n{ind}return {RESULT};\n"))));
    let brace = part.opening + 1;
    edits.push((brace, brace, cs(&format!("\n    {} {RESULT};", g(kind)))));
    if let Some(temp) = temp {
        let cut = &clean[..part.end.min(clean.len())];
        let lr = local_re();
        let mut declared = lr.search(cut, part.opening);
        while let Some(d) = &declared {
            if group(cut, d, 2) == temp { break; }
            let next = d[1].unwrap();
            declared = lr.search(cut, next);
        }
        let d = declared?;
        edits.push((d[2].unwrap(), d[3].unwrap(), cs("s32")));
    }
    Some(edit(source, &edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let lo = part.opening + 1;
    let hi = cl(clean, part.opening, '{', '}');
    if hi < 0 { return None; }
    let hi = hi as usize;
    if re(RESULT).search(clean, 0).is_some() { return Some(vec![]); }
    let kind = definition_type(source, clean, part.opening, name);
    let guard = find_guard(clean, lo, hi)?;
    let (Some(kind), Some(guard)) = (kind, guard) else { return Some(vec![]) };
    let (c0s, c0e) = guard.conditions[0];
    let tested_text = bare(strip(&clean[c0s..c0e]));
    let guard_re = cs(&format!(r"\(?\s*({IDENT})\s*!=\s*(?:NULL|0)\s*\)?"));
    let Some(tested) = super::wave3_m_util::fullmatch(&[&guard_re], 0, &tested_text) else { return Some(vec![]) };
    let pointer = group(&tested_text, &tested, 1).to_vec();
    let region = slice(clean, guard.opening, guard.closing);
    if re(&format!(r"(?<![\w.>])return\s+{}\s*;", g(&pointer))).search(region, 0).is_none() { return Some(vec![]); }
    let mut out: Vec<(Text, Text)> = vec![];
    let plain = build(source, &part, &kind, &guard, &pointer, None, hi);
    for local in finditer(&local_re(), clean, lo, hi) {
        let t = group(clean, &local, 2).to_vec();
        let child = build(source, &part, &kind, &guard, &pointer, Some(&t), hi);
        if let Some(c) = child {
            if !c.is_empty() && out.len() < LIMIT - 1 { out.push((cs("null_result_byte_temp"), c)); }
        }
    }
    let mut all = vec![(cs("null_result_fence"), plain?)];
    all.extend(out);
    Some(all)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "null_result_fence.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
