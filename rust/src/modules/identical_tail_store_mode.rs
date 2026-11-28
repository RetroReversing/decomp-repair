//! identical_tail_store_mode.py: two arms ending in the same float-zero store and `goto` get one of them stored through an
//! integer view (and its `do { } while (0);` fences unwrapped). Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m, slice, slice_from};
use super::{cs, wave3_m_util::{grp, span}};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "identical_tail_store_mode";
const LIMIT: usize = 24;

fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}

/// `re.sub(r'\s+', ' ', text).strip()`.
fn squash(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_space = false;
    for &c in t {
        if py_isspace(c) {
            if !in_space { out.push(' '); }
            in_space = true;
        } else { out.push(c); in_space = false; }
    }
    strip(&out).to_vec()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 { return vec![]; }
    let store_goto = re(r"(?<=[;{}])(\s*)([^;{}=]+?)\s*=\s*(0\.0f?)\s*;(\s*)goto\s+(\w+)\s*;");
    let labels = re_m(r"(?<![\w?:])(?:case\b[^:;{}\n]*|default|[A-Za-z_]\w*)[ \t]*:(?!:)(?=[ \t]*(?:\n|;|\w|\}))");
    let fence = re(r"\bdo\s*\{([^{}]*)\}\s*while\s*\(\s*0\s*\)\s*;");
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for m in finditer(&store_goto, &clean, opening, end) {
        let lhs = squash(grp(&clean, &m, 2).unwrap());
        if lhs.contains(&'(') && !lhs.windows(2).any(|w| w == ['-', '>']) && !lhs.contains(&'[') { continue; }
        let key = (lhs, grp(&clean, &m, 5).unwrap().to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(m),
            None => groups.push((key, vec![m])),
        }
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let mut emit = |text: Text, result: &mut Vec<(Text, Text)>| {
        if text != source && !result.iter().any(|(_, t)| *t == text) && result.len() < LIMIT {
            result.push((cs(FAMILY), text));
        }
    };
    for (_, found) in &groups {
        if found.len() < 2 { continue; }
        for m in found {
            let store = span(m, 2).0;
            let tail = span(m, 3).1 + 1;
            let mut view: Text = cs("*(s32 *)&");
            view.extend_from_slice(strip(grp(&clean, m, 2).unwrap()));
            view.extend(cs(" = 0;"));
            let mut plain = source[..store].to_vec();
            plain.extend_from_slice(&view);
            plain.extend_from_slice(slice_from(source, tail));
            emit(plain.clone(), &mut result);
            let before = finditer(&labels, &clean, opening, store);
            let seg = before.last().map_or(opening + 1, |l| l[1].unwrap());
            let fences = finditer(&fence, &clean, seg, store);
            if !fences.is_empty() {
                let mut text = plain;
                for f in fences.iter().rev() {
                    let (fs, fe) = span(f, 0);
                    let (bs, be) = span(f, 1);
                    let mut t: Text = text[..fs].to_vec();
                    t.extend_from_slice(strip(slice(source, bs, be)));
                    t.extend_from_slice(slice_from(&text, fe));
                    text = t;
                }
                emit(text, &mut result);
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "identical_tail_store_mode.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
