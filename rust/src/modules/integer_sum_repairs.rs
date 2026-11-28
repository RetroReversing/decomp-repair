//! integer_sum_repairs.py: m2c's pointer sums, `p = (i * 4) + base;`, as integer arithmetic in either order.
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice};
use super::wave3_m_util::{grp, strip};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "integer_pointer_sum";
const IDENT: &str = r"[A-Za-z_]\w*";

/// `_split_sum(rhs)`: `(left, right)` of a top-level `a + b`, or `None`.
pub fn split_sum(rhs: &[char]) -> Option<(Text, Text)> {
    let mut depth: i64 = 0;
    for (i, &ch) in rhs.iter().enumerate() {
        depth += (ch == '(') as i64 - (ch == ')') as i64;
        // rhs[i - 1:i] (for i == 0 that slice is empty), rhs[i + 1:i + 2] not in '+=' (an empty slice is "in")
        let prev_plus = i > 0 && rhs[i - 1] == '+';
        let next_ok = match rhs.get(i + 1) {
            Some(&n) => n != '+' && n != '=',
            None => false,
        };
        if depth == 0 && ch == '+' && !prev_plus && next_ok {
            let (left, right) = (strip(&rhs[..i]), strip(&rhs[i + 1..]));
            if left.is_empty() || right.is_empty() {
                return None;
            }
            let replaced: Text = right.iter().map(|&c| if c == '(' { ' ' } else { c }).collect();
            let first: Text = replaced.split(|&c| crate::scan::py_isspace(c)).find(|p| !p.is_empty()).unwrap().to_vec();
            return if !first.contains(&'+') { Some((left.to_vec(), right.to_vec())) } else { None };
        }
    }
    None
}

fn pointers(clean: &[char], span: (usize, usize), opening: usize, end: usize) -> BTreeSet<Text> {
    let signature = slice(clean, span.0, opening);
    let mut names = BTreeSet::new();
    for m in finditer(&re(&format!(r"\*\s*({IDENT})\s*[,)]")), signature, 0, signature.len()) {
        names.insert(grp(signature, &m, 1).unwrap().to_vec());
    }
    let region = slice(clean, opening, end);
    for m in finditer(&re_m(&format!(r"^[ \t]*[\w ]+?\*\s*({IDENT})\s*;")), region, 0, region.len()) {
        names.insert(grp(region, &m, 1).unwrap().to_vec());
    }
    names
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0);
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let pointers = pointers(&clean, span, opening, end);
    let byte_cast = re(&format!(r"\(\s*(?:u8|s8|char|unsigned char|signed char)\s*\*\s*\)\s*({IDENT})$"));
    let assign = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*([^;{{}}]+);"));
    let call = re(&format!(r"\b{IDENT}\s*\("));
    let mut sites: Vec<(usize, usize, Text, Text)> = vec![];
    for m in finditer(&assign, &clean, opening, end) {
        if !pointers.contains(grp(&clean, &m, 2).unwrap()) {
            continue;
        }
        let Some((left, right)) = split_sum(grp(&clean, &m, 3).unwrap()) else { continue };
        let cast = byte_cast.match_at(&left, 0);
        let (index, base);
        if cast.is_some() && !pointers.contains(&right) {
            index = right.clone();
            base = grp(&left, cast.as_ref().unwrap(), 1).unwrap().to_vec();
        } else if pointers.contains(&right) && !pointers.contains(&left) {
            index = left.clone();
            base = right.clone();
        } else if pointers.contains(&left) && !pointers.contains(&right) {
            index = right.clone();
            base = left.clone();
        } else {
            continue;
        }
        if call.search(&index, 0).is_some() || index.contains(&'"') {
            continue;
        }
        sites.push((m[6].unwrap(), m[7].unwrap(), index, base));
    }
    if sites.is_empty() {
        return vec![];
    }
    let s = |t: &[char]| -> String { t.iter().collect() };
    let rewrite = |chosen: &[(usize, usize, Text, Text)], index_first: bool| -> Text {
        let mut ordered = chosen.to_vec();
        ordered.sort();
        let mut text = source.to_vec();
        for (start, stop, index, base) in ordered.iter().rev() {
            let expr = if index_first {
                format!("({}) + (s32) {}", s(index), s(base))
            } else {
                format!("(s32) {} + ({})", s(base), s(index))
            };
            let mut t = text[..*start].to_vec();
            t.extend(cs(&format!("(void *) ({expr})")));
            t.extend_from_slice(&text[*stop..]);
            text = t;
        }
        text
    };
    let mut choices: Vec<Vec<(usize, usize, Text, Text)>> = vec![sites.clone()];
    if sites.len() > 1 {
        choices.extend(sites.iter().map(|x| vec![x.clone()]));
    }
    let mut result: Vec<(String, Text)> = vec![];
    for chosen in choices.iter().take(4) {
        for index_first in [true, false] {
            let text = rewrite(chosen, index_first);
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result.truncate(6);
    let _ = escape;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_sum_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        "integer_sum_repairs._split_sum" => Some(opt(split_sum(&text(a[0])), |(l, r)| tuple(&[s(&l), s(&r)]))),
        _ => None,
    }
}
