//! Rust twin of `float_clamp_flip_pin.py`: m2c's `(x > 0.0f) ? x : 0.0f` clamp in a loop, written as the game clamped it.
use super::csource::{blank, find};
use super::local_web_split::{blocks_of, identifiers, is_loop};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::escape;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "float_clamp_flip_pin";
const LIMIT: usize = 6;
const READ: &str = r"[A-Za-z_]\w*(?:\s*(?:->|\.)\s*[A-Za-z_]\w*|\s*\[\s*(?:\d+|[A-Za-z_]\w*)\s*\])*";

fn t(x: &str) -> Text {
    x.chars().collect()
}

/// `variants(source, name)`: one child per clamp statement in a loop (and one with every one of them).
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = clean[sp.0..sp.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + sp.0);
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let blocks = blocks_of(&clean, opening, end);
    let clamp = re(&format!(
        r"([ \t]*)([A-Za-z_]\w*)\s*=\s*\(?\s*\(\s*({READ})\s*>\s*0(?:\.0*)?f?\s*\)\s*\?\s*\(?\s*\3\s*\)?\s*:\s*\(?\s*0(?:\.0*)?f?\s*\)?\s*\)?\s*;[ \t]*\n"
    ));
    let mut found = vec![];
    for m in finditer(&clamp, &clean, opening, end) {
        let local = group(&clean, &m, 2);
        let is_float = re_m(&format!(r"^[ \t]*(?:register\s+)?(?:f32|float)\s+{}\s*;", escape(local).iter().collect::<String>()))
            .search(&clean[opening..], 0)
            .is_some();
        if !is_float {
            continue;
        }
        let at = m[0].unwrap();
        if !blocks.iter().any(|&(a, b)| a < at && at < b && is_loop(&clean, (a, b))) {
            continue;
        }
        found.push(m);
    }
    if found.is_empty() {
        return vec![];
    }
    let taken = identifiers(source);
    let mut zero = t("__repair_zero");
    while taken.contains(&zero) {
        zero.push('_');
    }
    let line_end = source[opening..].iter().position(|&c| c == '\n').map(|p| p + opening + 1).unwrap_or(0);
    let build = |chosen: &[&Vec<Option<usize>>]| -> Text {
        let mut text = source.to_vec();
        let mut order: Vec<&&Vec<Option<usize>>> = chosen.iter().collect();
        order.sort_by_key(|m| std::cmp::Reverse(m[0].unwrap()));
        for m in order {
            let ind = group(&clean, m, 1);
            let local = group(&clean, m, 2);
            let (es, ee) = span(m, 3);
            let mut e: Text = vec![];
            let mut prev_space = false;
            for &c in &source[es..ee] {
                if py_isspace(c) {
                    if !prev_space {
                        e.push(' ');
                    }
                    prev_space = true;
                } else {
                    e.push(c);
                    prev_space = false;
                }
            }
            let mut new: Text = vec![];
            let mut push = |x: &[char]| new.extend_from_slice(x);
            push(ind);
            push(local);
            push(&t(" = "));
            push(&e);
            push(&t(";\n"));
            push(ind);
            push(&t("if ("));
            push(local);
            push(&t(" < ("));
            push(&zero);
            push(&t(" = 0.0f))\n"));
            push(ind);
            push(&t("{\n"));
            push(ind);
            push(&t("  "));
            push(local);
            push(&t(" = "));
            push(&zero);
            push(&t(";\n"));
            push(ind);
            push(&t("}\n"));
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            let mut next = text[..ms].to_vec();
            next.extend(new);
            next.extend_from_slice(&text[me..]);
            text = next;
        }
        let mut out = text[..line_end].to_vec();
        out.extend(t("  f32 "));
        out.extend_from_slice(&zero);
        out.extend(t(";\n"));
        out.extend_from_slice(&text[line_end..]);
        out
    };
    let mut out: Vec<(String, Text)> = found.iter().map(|m| (FAMILY.to_string(), build(&[m]))).collect();
    if found.len() > 1 {
        let all: Vec<&Vec<Option<usize>>> = found.iter().collect();
        out.push((FAMILY.to_string(), build(&all)));
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "float_clamp_flip_pin.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[fs(&t(f)), fs(x)]))),
        _ => None,
    }
}
