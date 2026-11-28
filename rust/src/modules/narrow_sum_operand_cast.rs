//! narrow_sum_operand_cast.py: a parenthesised sum cast to the narrow store's own type.
//! Fully ported (never `None`).
use super::{cs, rx};
use crate::modules::csource;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const NARROW: &str = r"(?:u8|s8|u16|s16|char|short|unsigned char|unsigned short|signed char|signed short)";

fn re(p: &str) -> Regex { rx(&[&cs(p)], 0) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn rstrip(t: &[char]) -> &[char] {
    let mut b = t.len();
    while b > 0 && py_isspace(t[b - 1]) { b -= 1; }
    &t[..b]
}

fn element_types(clean: &[char]) -> Vec<(Text, Text)> {
    let r = re(&format!(r"(?:^|[;{{}}\n])\s*(?:extern\s+)?({NARROW})\s+([A-Za-z_]\w*)\s*\["));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in r.find_all(clean) {
        let (t, n) = (clean[m[2].unwrap()..m[3].unwrap()].to_vec(), clean[m[4].unwrap()..m[5].unwrap()].to_vec());
        match out.iter_mut().find(|(k, _)| *k == n) { Some(e) => e.1 = t, None => out.push((n, t)) }
    }
    out
}

fn store_type(lhs: &[char], arrays: &[(Text, Text)]) -> Option<Text> {
    let l = csource::strip(lhs);
    if let Some(d) = re(&format!(r"^\(?\s*\*\s*\(\s*({NARROW})\s*\*\s*\)")).match_at(l, 0) {
        return Some(l[d[2].unwrap()..d[3].unwrap()].to_vec());
    }
    if let Some(i) = re(r"^\(?\s*([A-Za-z_]\w*)\s*\[").match_at(l, 0) {
        let n = &l[i[2].unwrap()..i[3].unwrap()];
        return arrays.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    }
    None
}

fn groups(rhs: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let (mut depth, mut top_ops) = (0i64, 0);
    for &c in rhs {
        if c == '(' || c == '[' { depth += 1 }
        else if c == ')' || c == ']' { depth -= 1 }
        else if (c == '+' || c == '-') && depth == 0 { top_ops += 1 }
    }
    if top_ops == 0 { return out; }
    let literal = re(r"(?<![\w.])(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*(?![\w.])");
    let tail = re(r"[+\-*/(<>=&|^%]\s*$");
    let word_end = re(r"\w$");
    let casted = re(&format!(r"\s*\(?\s*{NARROW}"));
    let mut i = 0;
    while i < rhs.len() {
        if rhs[i] == '(' {
            let before = rstrip(&rhs[..i]);
            let (mut level, mut j) = (0i64, i);
            while j < rhs.len() {
                level += (rhs[j] == '(') as i64 - (rhs[j] == ')') as i64;
                if level == 0 { break; }
                j += 1;
            }
            let inner = csource::sl(rhs, i + 1, j);
            let at_top = rhs[..i].iter().filter(|&&c| c == '(').count() == rhs[..i].iter().filter(|&&c| c == ')').count();
            let after_op = before.last().is_some_and(|&c| c == '+' || c == '-');
            let cast_like = before.last() == Some(&')') || word_end.search(before, 0).is_some();
            let (mut sum_inside, mut d) = (false, 0i64);
            for (k, &ch) in inner.iter().enumerate() {
                if ch == '(' || ch == '[' { d += 1 }
                else if ch == ')' || ch == ']' { d -= 1 }
                else if (ch == '+' || ch == '-') && d == 0 && k > 0 && !csource::strip(&inner[..k]).is_empty()
                    && tail.search(&inner[..k], 0).is_none() { sum_inside = true; }
            }
            if at_top && after_op && !cast_like && sum_inside && literal.search(inner, 0).is_some() && casted.match_at(inner, 0).is_none() {
                out.push((i, j + 1));
            }
            i = j + 1;
            continue;
        }
        i += 1;
    }
    out
}

fn edits(source: &[char], name: &[char]) -> Vec<(usize, usize, Text, Text)> {
    let Some(span) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    let arrays = element_types(&clean);
    let stmt = re(r"(?<![=!<>+\-*/&|^%])([^;{}=\n][^;{}=]*?)\s=\s([^;{}=][^;{}]*?);");
    let limited = &clean[..span.1];
    let mut out = vec![];
    let mut pos = span.0;
    while let Some(m) = stmt.search(limited, pos) {
        pos = m[1].unwrap();
        let Some(t) = store_type(&limited[m[2].unwrap()..m[3].unwrap()], &arrays) else { continue };
        let (rs, re_) = (m[4].unwrap(), m[5].unwrap());
        for (lo, hi) in groups(&clean[rs..re_]) {
            out.push((rs + lo, rs + hi, t.clone(), source[rs + lo..rs + hi].to_vec()));
        }
    }
    out
}

fn apply(source: &[char], es: &[(usize, usize, Text, Text)]) -> Text {
    let mut v = es.to_vec();
    v.sort_by(|a, b| b.cmp(a));
    let mut s = source.to_vec();
    for (lo, hi, t, text) in v {
        s = join(&[&s[..lo], &cs("("), &t, &cs(") "), &text, &s[hi..]]);
    }
    s
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let es = edits(source, name);
    let mut out: Vec<(Text, Text)> = es.iter().map(|e| (cs("narrow_sum_operand_cast"), apply(source, std::slice::from_ref(e)))).collect();
    if es.len() > 1 { out.push((cs("narrow_sum_operand_cast_all"), apply(source, &es))); }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_sum_operand_cast.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
