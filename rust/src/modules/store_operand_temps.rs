//! store_operand_temps.py: a store whose value reads two array elements, the elements loaded into block-scoped temporaries first.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::wave3_m_util::strip;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "store_operand_temps";
const LIMIT: usize = 6;

/// `re.sub(r'\s+', '', t)`.
fn squeeze(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `_pure(expr)`: no `?`, `;`, braces, `++`, `--`, assignment or call.
fn pure(expr: &[char]) -> bool {
    re(&format!(r"[?;{{}}]|\+\+|--|(?<![=!<>])=(?!=)|{IDENT}\s*\(")).search(expr, 0).is_none()
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let store = re(&format!(r"(?<![\w.>])(?P<lhs>{IDENT}\s*\[[^\]\[;]+\])\s*=(?!=)\s*(?P<e>[^;{{}}]+);"));
    let elem = re(&format!(r"(?<![\w.>]){IDENT}\s*\[[^\]\[]+\]"));
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&store, clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let (es, ee) = span(&hit, 2);
        let expr = &clean[es..ee];
        if !pure(expr) {
            continue;
        }
        let mut elems: Vec<Text> = vec![];
        for m in elem.find_all(expr) {
            let text = squeeze(&expr[m[0].unwrap()..m[1].unwrap()]);
            if !elems.contains(&text) {
                elems.push(text);
            }
        }
        if elems.len() != 2 {
            continue;
        }
        let raw_e = &source[es..ee];
        let (ls, le) = span(&hit, 1);
        let lhs = &source[ls..le];
        let reversed: Vec<Text> = vec![elems[1].clone(), elems[0].clone()];
        for order in [&elems, &reversed] {
            let names = [(&order[0], "t0"), (&order[1], "t1")];
            let mut body: Text = vec![];
            let mut last = 0;
            for m in elem.find_all(raw_e) {
                let (a, b) = (m[0].unwrap(), m[1].unwrap());
                body.extend_from_slice(&raw_e[last..a]);
                let key = squeeze(&raw_e[a..b]);
                match names.iter().find(|(e, _)| **e == key) {
                    Some((_, n)) => body.extend(n.chars()),
                    None => body.extend_from_slice(&raw_e[a..b]),
                }
                last = b;
            }
            body.extend_from_slice(&raw_e[last..]);
            let body = strip(&body).to_vec();
            let decl: String = names.iter().map(|(e, n)| format!("{n} = {}", e.iter().collect::<String>())).collect::<Vec<_>>().join(", ");
            let first: String = order[0].iter().collect();
            let text = format!(
                "{{ __typeof__({first}) {decl}; {} = {}; }}",
                lhs.iter().collect::<String>(),
                body.iter().collect::<String>()
            );
            out.push((cs(FAMILY), edit(source, &[(hs, he, cs(&text))])));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_operand_temps.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
