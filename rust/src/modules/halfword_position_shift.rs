//! halfword_position_shift.py: positions built from a halfword loop counter typed as halfwords, `* 4` written `<< 2`.
//! Public Python-named function: `variants(source, name)`. The typed `_scan` kernels give the same answers as the pure
//! Python loops, so the loops are ported.
use super::cs;
use super::escape;
use super::integer_repair_support::{edit, locals_for, split_plain_declarations, view, Decl, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, slice_from, span};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "halfword_position_shift";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn t_of(s: &str) -> Text {
    s.chars().collect()
}

fn half(kind: &str) -> Option<&'static str> {
    match kind {
        "u16" | "unsigned short" => Some("u16"),
        "s16" | "short" | "signed short" => Some("s16"),
        _ => None,
    }
}

fn wide(kind: &str) -> bool {
    matches!(kind, "s32" | "u32" | "int" | "signed int" | "unsigned int")
}

fn shift_of(k: &str) -> &'static str {
    match k {
        "2" => "1",
        "4" => "2",
        "8" => "3",
        _ => "4",
    }
}

/// `_names(text)`.
fn names(text: &[char]) -> BTreeSet<Text> {
    re(&format!(r"(?<![\w.>]){IDENT}")).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `_positions(part, decls, counters)`.
fn positions(part: &super::integer_repair_support::View, decls: &[(Text, (Decl, String))], counters: &BTreeSet<Text>) -> BTreeSet<Text> {
    let mut found: BTreeSet<Text> = BTreeSet::new();
    let bad = re(r"[/%&|^?:<>!~]|\w\s*\(|\+\+|--|\[");
    let cast = re(r"\(\s*[su](?:8|16|32)\s*\)");
    let region = slice(&part.clean, part.opening, part.end);
    let mut changed = true;
    while changed {
        changed = false;
        for (name, _) in decls {
            if found.contains(name) || counters.contains(name) {
                continue;
            }
            let pat = re(&format!(r"(?<![\w.>]){}\s*=(?!=)\s*([^;{{}}]*);", st(&escape(name))));
            let rhs: Vec<Text> = pat.find_all(region).iter().map(|m| group(region, m, 1).to_vec()).collect();
            if rhs.is_empty() {
                continue;
            }
            let rejected = rhs.iter().any(|r| {
                let stripped = super::csource::sub(&cast, r, &[]);
                let mut t = Vec::with_capacity(stripped.len());
                let mut i = 0;
                while i < stripped.len() {
                    if stripped[i] == '-' && stripped.get(i + 1) == Some(&'>') {
                        t.push('.');
                        i += 2;
                    } else {
                        t.push(stripped[i]);
                        i += 1;
                    }
                }
                bad.search(&t, 0).is_some()
            });
            if rejected {
                continue;
            }
            let product = rhs.iter().any(|r| {
                counters.iter().any(|c| {
                    let e = st(&escape(c));
                    re(&format!(r"(?<![\w.>])({e})\s*\*|\*\s*({e})\b")).search(r, 0).is_some()
                })
            });
            if product || rhs.iter().any(|r| names(r).intersection(&found).next().is_some()) {
                found.insert(name.clone());
                changed = true;
            }
        }
    }
    found
}

/// `_group_start(text, shut)`.
fn group_start(text: &[char], shut: usize) -> isize {
    let mut depth = 0i64;
    let mut at = shut as isize;
    while at >= 0 {
        let c = text[at as usize];
        depth += (c == ')') as i64 - (c == '(') as i64;
        if depth == 0 {
            return at;
        }
        at -= 1;
    }
    -1
}

fn fullmatch(pattern: &str, text: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(text, 0).is_some()
}

/// `_shifted(source, clean, start, end, names)`.
fn shifted(source: &[char], clean: &[char], start: usize, end: usize, wanted: &BTreeSet<Text>) -> Text {
    let pattern = re(r"\*\s*(2|4|8|16)\b(?!\s*[\w(.\[])");
    let before = re(r"(?:^|[(,=+\-])\s*$");
    let word_re = re(&format!(r"(?<![\w.>]){IDENT}$"));
    let tail_word = re(r"[\w)\]]\s*$");
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&pattern, clean, start, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let left = rstrip(&clean[..hs]);
        let opening;
        if left.last() == Some(&')') {
            let o = group_start(left, left.len() - 1);
            if o < 0 {
                continue;
            }
            opening = o as usize;
            if tail_word.search(&clean[..opening], 0).is_some() {
                continue;
            }
            let operand = &left[opening..];
            let inner = names(&operand[1..operand.len() - 1]);
            if inner.intersection(wanted).next().is_none()
                || (fullmatch(r"\(\s*[\w\s]+\*?\s*\)", operand) && names(operand).intersection(wanted).next().is_none())
            {
                continue;
            }
        } else {
            let Some(word) = word_re.search(left, 0) else { continue };
            let (ws, we) = (word[0].unwrap(), word[1].unwrap());
            if !wanted.contains(&left[ws..we].to_vec()) {
                continue;
            }
            opening = ws;
        }
        if before.search(&clean[..opening], 0).is_none() {
            continue;
        }
        let k = st(group(clean, &hit, 1));
        edits.push((opening, he, t_of(&format!("({} << {})", st(slice(source, opening, left.len())), shift_of(&k)))));
    }
    edits.sort();
    let mut taken: Vec<(usize, usize)> = vec![];
    let mut out = vec![];
    for (a, b, text) in edits {
        if taken.iter().any(|&(x, y)| a < y && x < b) {
            continue;
        }
        taken.push((a, b));
        out.push((a, b, text));
    }
    if out.is_empty() { source.to_vec() } else { edit(source, &out) }
}

/// `_one_per_line(source, name)`.
fn one_per_line(source: &[char], name: &[char]) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let one = format!(r"(?:{INTEGER})\s+{IDENT}\s*;");
    let pat = re_m(&format!(r"^([ \t]*)({one}(?:[ \t]*{one})+)[ \t]*$"));
    let one_re = re(&one);
    let region = slice(source, part.opening, part.end);
    let mut body: Text = vec![];
    let mut at = 0;
    for m in pat.find_all(region) {
        let (s0, e0) = (m[0].unwrap(), m[1].unwrap());
        body.extend_from_slice(&region[at..s0]);
        let indent = group(region, &m, 1);
        let decls = group(region, &m, 2);
        let mut first = true;
        for d in one_re.find_all(decls) {
            if !first {
                body.push('\n');
            }
            first = false;
            body.extend_from_slice(indent);
            body.extend_from_slice(trim(&decls[d[0].unwrap()..d[1].unwrap()]));
        }
        at = e0;
    }
    body.extend_from_slice(&region[at..]);
    let mut out = slice(source, 0, part.opening).to_vec();
    out.extend(body);
    out.extend_from_slice(slice_from(source, part.end));
    out
}

fn trim(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

/// `_terms(text)`: the top-level terms of a sum of `+` only.
fn terms(text: &[char]) -> Option<Vec<Text>> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && c == '-' && text.get(at + 1) != Some(&'>') {
            return None;
        }
        if depth == 0 && c == '+' {
            out.push(trim(&text[start..at]).to_vec());
            start = at + 1;
        }
    }
    out.push(trim(slice_from(text, start)).to_vec());
    if out.len() > 1 && out.iter().all(|t| !t.is_empty()) { Some(out) } else { None }
}

/// `_product_last(source, name, positions, counters)`.
fn product_last(source: &[char], name: &[char], found: &BTreeSet<Text>, counters: &BTreeSet<Text>) -> Text {
    let Some(part) = view(source, name) else { return source.to_vec() };
    let pat = re(&format!(r"(?<![\w.>])({IDENT})\s*=(?!=)\s*([^;{{}}]*);"));
    let region = slice(&part.clean, 0, part.end);
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in pat.find_all(region) {
        if hit[0].unwrap() < part.opening || !found.contains(&group(region, &hit, 1).to_vec()) {
            continue;
        }
        let (rs, re_) = span(&hit, 2);
        let Some(ts) = terms(slice(source, rs, re_)) else { continue };
        let product: Vec<usize> = ts
            .iter()
            .enumerate()
            .filter(|(_, term)| {
                counters.iter().any(|c| {
                    let e = st(&escape(c));
                    fullmatch(&format!(r".*(?<![\w.>]){e}\s*\*.*|.*\*\s*{e}\b.*"), term)
                })
            })
            .map(|(k, _)| k)
            .collect();
        if product.len() != 1 || product[0] == ts.len() - 1 {
            continue;
        }
        let mut moved: Vec<Text> = ts[..product[0]].to_vec();
        moved.extend_from_slice(&ts[product[0] + 1..]);
        moved.push(ts[product[0]].clone());
        edits.push((rs, re_, t_of(&moved.iter().map(|t| st(t)).collect::<Vec<_>>().join(" + "))));
    }
    if edits.is_empty() { source.to_vec() } else { edit(source, &edits) }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let split = split_plain_declarations(source, name, &[]);
    let Some(part) = view(&split, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let mut decls: Vec<(Text, (Decl, String))> = vec![];
    for decl in locals_for(&part) {
        let kind = st(decl.type_(&part)).split(py_isspace).filter(|x| !x.is_empty()).collect::<Vec<_>>().join(" ");
        let n = decl.name(&part).to_vec();
        match decls.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = (decl, kind),
            None => decls.push((n, (decl, kind))),
        }
    }
    let counters: BTreeSet<Text> = decls
        .iter()
        .filter(|(n, (_, kind))| half(kind).is_some() && re(&format!(r"\bfor\s*\(\s*{}\s*=", st(&escape(n)))).search(part.body(), 0).is_some())
        .map(|(n, _)| n.clone())
        .collect();
    let Some(first) = counters.iter().next() else { return vec![] };
    let kind = half(&decls.iter().find(|(k, _)| k == first).unwrap().1 .1).unwrap();
    let found = positions(&part, &decls, &counters);
    let retype: Vec<Text> = found.iter().filter(|n| wide(&decls.iter().find(|(k, _)| k == *n).unwrap().1 .1)).cloned().collect();
    if retype.is_empty() {
        return vec![];
    }
    let edits: Vec<(usize, usize, Text)> = retype
        .iter()
        .map(|n| {
            let d = &decls.iter().find(|(k, _)| k == n).unwrap().1 .0;
            (d.type_span.0, d.type_span.1, t_of(kind))
        })
        .collect();
    let typed = one_per_line(&edit(&split, &edits), name);
    let mut out: Vec<Text> = vec![];
    let retype_set: BTreeSet<Text> = retype.iter().cloned().collect();
    for wanted in [&retype_set, &found] {
        let Some(again) = view(&typed, name) else { break };
        let child = shifted(&typed, &again.clean, again.opening + 1, again.end, wanted);
        if child != typed {
            out.push(child.clone());
            out.push(product_last(&child, name, &found, &counters));
        }
    }
    out.push(typed);
    let mut seen: Vec<Text> = vec![];
    let mut result = vec![];
    for child in out {
        if !seen.contains(&child) && child != source {
            seen.push(child.clone());
            result.push((FAMILY.to_string(), child));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_position_shift.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
