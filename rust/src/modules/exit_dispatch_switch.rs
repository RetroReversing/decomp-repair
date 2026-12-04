//! exit_dispatch_switch.py: a loop's (or void function's) `if (v == K) {... continue;}` guards and last
//! `if (v != K2) continue;`, as a `switch`. `variants` answers `None` (keep the Python) only where Python raises
//! (a loop-head label whose text no longer starts the source line it was found on).
use super::arm_block_support::statements;
use super::c_scan::{close, header_before};
use super::csource::{blank, sl, strip, sub};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{re, rstrip};
use super::wave3_m_util::{fullmatch, grp, rfind_ch, span};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "exit_dispatch_switch";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String { t.iter().collect() }
fn equal() -> Regex { re(&format!(r"if\s*\(\s*({IDENT})\s*==\s*({NUMBER})\s*\)\s*\{{")) }
fn unequal() -> Regex { re(&format!(r"if\s*\(\s*({IDENT})\s*!=\s*({NUMBER})\s*\)\s*")) }
fn label_re() -> Regex { re(&format!(r"(?!case\b|default\b)({IDENT})\s*:(?!:)\s*")) }
const FENCE: &str = r"(?:do\s*)?\{(.*)\}(?:\s*while\s*\(\s*0\s*\)\s*;)?";

fn loops(part: &View) -> Vec<(usize, isize, &'static str)> {
    let clean = &part.clean;
    let mut found = vec![];
    let region = sl(clean, part.opening + 1, part.end).to_vec();
    let header = re(r"(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))");
    for hit in re(r"\{").find_all(&region) {
        let opening = part.opening + 1 + span(&hit, 0).0;
        let h = header_before(clean, opening as isize).unwrap_or_default();
        if fullmatch(&[&cs(header_pattern())], 0, &h).is_some() {
            let closing = close(clean, opening as isize, &cs("{"), &cs("}")).unwrap_or(-1);
            if closing > 0 { found.push((opening, closing, "continue")); }
        }
    }
    let _ = header;
    let upto = &clean[..part.opening];
    let cut = [rfind_ch(upto, ';', 0, upto.len()), rfind_ch(upto, '}', 0, upto.len())].iter().filter_map(|x| *x).max().map_or(0, |p| p + 1);
    if re(&format!(r"\bvoid\s+{IDENT}\s*\(")).search(&upto[cut..], 0).is_some() {
        found.push((part.opening, close(clean, part.opening as isize, &cs("{"), &cs("}")).unwrap_or(-1), "return"));
    }
    found
}

fn header_pattern() -> &'static str { r"(?:for\s*\(\s*;\s*;\s*\)|while\s*\(\s*1\s*\))" }

type Item = (usize, usize, Vec<(Text, usize, usize)>);

fn items_of(clean: &[char], opening: usize, closing: usize) -> Vec<Item> {
    let mut items = vec![];
    let lab = label_re();
    for (s, e) in statements(clean, opening as isize + 1, closing as isize).unwrap_or_default() {
        let mut start = s;
        let mut labels = vec![];
        while let Some(h) = lab.match_at(&clean[..e], start) {
            labels.push((grp(clean, &h, 1).unwrap().to_vec(), start, h[1].unwrap()));
            start = h[1].unwrap();
        }
        items.push((start, e, labels));
    }
    items
}

fn leaves(text: &[char], exit_word: &str, heads: &HashSet<Text>) -> bool {
    let mut text = strip(text).to_vec();
    let fence = cs(FENCE);
    while let Some(h) = { let r = rx(&[&fence], DOTALL); fullmatch_flags(&r, &text) } {
        text = strip(grp(&text, &h, 1).unwrap()).to_vec();
    }
    if fullmatch(&[&cs(&format!(r"{exit_word}\s*;"))], 0, &text).is_some() { return true; }
    match fullmatch(&[&cs(&format!(r"goto\s+({IDENT})\s*;"))], 0, &text) {
        Some(j) => heads.contains(grp(&text, &j, 1).unwrap()),
        None => false,
    }
}

fn fullmatch_flags(_r: &Regex, text: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(FENCE)], DOTALL, text) }

fn unfenced_unequal(text: &[char], exit_word: &str, heads: &HashSet<Text>) -> Option<(Text, Text)> {
    let mut text = strip(text).to_vec();
    loop {
        if let Some(h) = unequal().match_at(&text, 0) {
            return if leaves(&text[h[1].unwrap()..], exit_word, heads) { Some((grp(&text, &h, 1).unwrap().to_vec(), grp(&text, &h, 2).unwrap().to_vec())) } else { None };
        }
        let f = fullmatch(&[&cs(FENCE)], DOTALL, &text)?;
        text = strip(grp(&text, &f, 1).unwrap()).to_vec();
    }
}

fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' }

fn own_break(text: &[char]) -> bool {
    let (mut stack, mut boundary, mut parens): (Vec<bool>, usize, i64) = (vec![], 0, 0);
    let hdr = rx(&[&cs(r"(?:\b(?:for|while|switch)\s*\(.*\)|\bdo)$")], DOTALL);
    for (at, &c) in text.iter().enumerate() {
        if c == '(' || c == ')' {
            parens += if c == '(' { 1 } else { -1 };
        } else if parens != 0 {
            continue;
        } else if c == '{' {
            let header = strip(sl(text, boundary, at)).to_vec();
            stack.push(hdr.search(&header, 0).is_some());
            boundary = at + 1;
        } else if c == '}' {
            stack.pop();
            boundary = at + 1;
        } else if c == ';' {
            boundary = at + 1;
        } else if !stack.iter().any(|&b| b) && text[at..].starts_with(&cs("break")) && !text.get(at + 5).map_or(false, |&n| is_word(n))
            && (at == 0 || (!text[at - 1].is_alphanumeric() && text[at - 1] != '_')) {
            return true;
        }
    }
    false
}

fn stage(part: &View, text: &[char], start: usize) -> Option<Text> {
    let t = strip(text);
    let hit = fullmatch(&[&cs(&format!(r"({IDENT})\s*=(?!=)([^=;{{}}]*);"))], 0, t)?;
    let casts = re(&format!(r"(?<![\w\])\s])\s*\(\s*(?:(?:unsigned|signed|struct)\s+)?{IDENT}[\s*]*\)"));
    let value = sub(&casts, &[cs("="), grp(t, &hit, 2).unwrap().to_vec()].concat(), &cs(" "));
    if re(&format!(r"\+\+|--|{IDENT}\s*\(|\)\s*\(")).search(&value, 0).is_some() { return None; }
    let name = st(grp(t, &hit, 1).unwrap());
    let declared = re(&format!(r"[{{;]\s*(?:(?:unsigned|signed)\s+)?(?!return\b){IDENT}[\s*]+{name}\s*;")).search(sl(&part.clean, part.opening, start), 0);
    declared.map(|_| name.chars().collect())
}

fn only_in(part: &View, local: &[char], spans: &[(usize, usize)]) -> bool {
    let region = sl(&part.clean, part.opening, part.end).to_vec();
    let mut outside = 0;
    for hit in re(&format!(r"\b{}\b", st(local))).find_all(&region) {
        let at = part.opening + span(&hit, 0).0;
        if !spans.iter().any(|&(lo, hi)| lo <= at && at < hi) { outside += 1; }
    }
    outside == 1
}

fn lstrip_len(t: &[char]) -> usize { t.iter().take_while(|&&c| crate::scan::py_isspace(c)).count() }

fn lstrip(t: &[char]) -> &[char] { &t[lstrip_len(t)..] }

fn body_lines(source: &[char], lo: usize, hi: usize, indent: &[char]) -> Vec<Text> {
    let mut lines: Vec<Text> = sl(source, lo, hi).split(|&c| c == '\n').map(|l| rstrip(l).to_vec()).collect();
    let blank_line = |l: &Text| strip(l).is_empty();
    while !lines.is_empty() && blank_line(&lines[0]) { lines.remove(0); }
    while !lines.is_empty() && blank_line(lines.last().unwrap()) { lines.pop(); }
    let rest: Vec<&Text> = lines.iter().skip(1).filter(|l| !blank_line(l)).collect();
    let mut width = rest.iter().map(|l| lstrip_len(l)).min().unwrap_or(0);
    if !lines.is_empty() && !rest.is_empty() {
        let first = lstrip_len(&lines[0]);
        if first != 0 { width = width.min(first); }
    }
    lines.iter().map(|line| {
        if blank_line(line) { return vec![]; }
        let head = &line[..width.min(line.len())];
        let tail: &[char] = if !head.is_empty() && head.iter().all(|&c| crate::scan::py_isspace(c)) { &line[width.min(line.len())..] } else { lstrip(line) };
        [indent.to_vec(), tail.to_vec()].concat()
    }).collect()
}

fn region(part: &View, opening: usize, closing: isize, exit_word: &str) -> Option<Option<Text>> {
    let (clean, source) = (&part.clean, &part.source);
    if closing < 0 { return Some(None); }
    let items = items_of(clean, opening, closing as usize);
    let heads: HashSet<Text> = if !items.is_empty() && exit_word == "continue" { items[0].2.iter().map(|l| l.0.clone()).collect() } else { HashSet::new() };
    let mut end = items.len();
    let text = |i: usize| sl(clean, items[i].0, items[i].1);
    let exit_text = cs(&format!(r"{exit_word}\s*;"));
    if exit_word == "continue" && end > 1 && fullmatch(&[&cs(r"break\s*;")], 0, text(end - 1)).is_some() && items[end - 1].2.is_empty()
        && fullmatch(&[&exit_text], 0, text(end - 2)).is_some() { end -= 1; }
    let eq = equal();
    let Some(first) = (0..end).find(|&i| eq.match_at(text(i), 0).is_some()) else { return Some(None) };
    let name = grp(text(first), &eq.match_at(text(first), 0).unwrap(), 1).unwrap().to_vec();
    let (mut arms, mut constants, mut stages): (Vec<(usize, usize)>, Vec<Text>, Vec<(Text, usize, usize)>) = (vec![], vec![], vec![]);
    let mut last: Option<(Text, usize)> = None;
    let mut at = first;
    let tail_re = format!(r"(?:^|[;{{}}])\s*({exit_word}\s*;)$");
    while at < end {
        let (start, stop, ref labels) = items[at];
        if !labels.is_empty() && at != first { return Some(None); }
        if let Some(hit) = eq.match_at(&clean[..stop], start) {
            if grp(clean, &hit, 1).unwrap() == name.as_slice() {
                let brace = hit[1].unwrap() - 1;
                let shut = close(clean, brace as isize, &cs("{"), &cs("}")).unwrap_or(-1);
                if shut != stop as isize - 1 { return Some(None); }
                let inner = rstrip(sl(clean, brace + 1, shut as usize)).to_vec();
                let tail = re(&tail_re).search(&inner, 0);
                let k = grp(clean, &hit, 2).unwrap().to_vec();
                match tail {
                    Some(t) if !constants.contains(&k) => {
                        constants.push(k);
                        arms.push((brace + 1, brace + 1 + span(&t, 1).0));
                        at += 1;
                        continue;
                    }
                    _ => break,
                }
            }
        }
        if let Some((n, k)) = unfenced_unequal(sl(clean, start, stop), exit_word, &heads) {
            if n == name {
                if constants.contains(&k) { return Some(None); }
                last = Some((k, at));
                break;
            }
        }
        let local = stage(part, sl(clean, start, stop), opening);
        match local {
            None => break,
            Some(l) if l == name => break,
            Some(l) => { stages.push((l, start, stop)); at += 1; }
        }
    }
    if arms.is_empty() { return Some(None); }
    let (rest_from, moved): (usize, Vec<(Text, usize, usize)>);
    if let Some((k, idx)) = &last {
        constants.push(k.clone());
        rest_from = idx + 1;
        moved = stages;
    } else {
        if arms.len() < 2 { return Some(None); }
        rest_from = if !stages.is_empty() { at - stages.len() } else { at };
        moved = vec![];
    }
    if (rest_from..end).any(|i| !items[i].2.is_empty()) { return Some(None); }
    let mut rest_end = end;
    if rest_end > rest_from && fullmatch(&[&exit_text], 0, text(rest_end - 1)).is_some() { rest_end -= 1; }
    let rest = if rest_end > rest_from { Some((items[rest_from].0, items[rest_end - 1].1)) } else { None };
    if last.is_some() && rest.is_none() { return Some(None); }
    let lab = rx(&[&cs(&format!(r"(?:^|[;{{}}])\s*(?!case\b|default\b)({IDENT})\s*:(?!:)\s*"))], 0);
    for &(lo, hi) in arms.iter().chain(rest.iter()) {
        let seg = sl(clean, lo, hi);
        if own_break(seg) || lab.search(seg, 0).is_some() { return Some(None); }
    }
    for (local, _, _) in &moved {
        let mut spans = vec![rest.unwrap()];
        spans.extend(moved.iter().filter(|m| m.0 == *local).map(|m| (m.1, m.2)));
        if !only_in(part, local, &spans) { return Some(None); }
    }
    let begin = items[first].0;
    let line_start = rfind_ch(source, '\n', 0, begin).map_or(0, |p| p + 1);
    let indent: Text = sl(source, line_start, begin).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let deeper = [indent.clone(), cs("    ")].concat();
    let j = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
    let mut out: Vec<Text> = vec![j(&[&cs("switch ("), &name, &cs(") {")])];
    for (index, &(lo, hi)) in arms.iter().enumerate() {
        out.push(j(&[&indent, &cs("case "), &constants[index], &cs(":")]));
        out.extend(body_lines(source, lo, hi, &deeper));
        out.push(j(&[&deeper, &cs("break;")]));
    }
    if rest.is_some() || !moved.is_empty() {
        out.push(if last.is_some() { j(&[&indent, &cs("case "), constants.last().unwrap(), &cs(":")]) } else { j(&[&indent, &cs("default:")]) });
        for (_, lo, hi) in &moved { out.push(j(&[&deeper, sl(source, *lo, *hi)])); }
        if let Some(r) = rest { out.extend(body_lines(source, r.0, r.1, &deeper)); }
        out.push(j(&[&deeper, &cs("break;")]));
    }
    out.push(j(&[&indent, &cs("}")]));
    let stop = items.last().unwrap().1;
    let joined: Text = out.join(&'\n');
    let mut changes: Vec<(usize, usize, Text)> = vec![(begin, stop, joined.clone())];
    let body = sl(clean, part.opening, part.end).to_vec();
    for (label, lo, _) in &items[0].2 {
        let l = st(label);
        let uses: Vec<usize> = re(&format!(r"\bgoto\s+{l}\b")).find_all(&body).iter().map(|m| part.opening + span(m, 0).0).collect();
        if !uses.is_empty() && uses.iter().all(|&u| begin <= u && u < stop) && re(&format!(r"\bgoto\s+{l}\b")).search(&joined, 0).is_none() {
            let m = re(&format!(r"{l}[ \t]*:[ \t]*\n?")).match_at(source, *lo)?;
            changes.push((*lo, m[1].unwrap(), vec![]));
        }
    }
    changes.sort();
    Some(Some(edit(source, &changes)))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !part.body().windows(2).any(|w| w == ['i', 'f']) { return Some(vec![]); }
    let mut results: Vec<(String, Text)> = vec![];
    for (opening, closing, exit_word) in loops(&part) {
        if let Some(text) = region(&part, opening, closing, exit_word)? {
            if text != source && !results.iter().any(|(_, t)| *t == text) { results.push((FAMILY.to_string(), text)); }
        }
    }
    let _ = blank;
    results.truncate(LIMIT);
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_dispatch_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
