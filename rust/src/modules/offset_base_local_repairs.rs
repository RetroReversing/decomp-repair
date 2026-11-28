//! offset_base_local_repairs.py: a pointer moved back by a constant, held in a local before the sum it is part of.
//! Nothing is left to Python.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::scan::py_isspace;

type S = Vec<char>;
const FAMILY: &str = "offset_base_local";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn st(x: &[char]) -> String { x.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if re(r"__repair_offset").search(slice(&clean, opening, end), 0).is_some() {
        return vec![];
    }
    let sum = re(&format!(
        r"(?P<left>{IDENT})\s*\+\s*\(\s*(?P<base>{IDENT})\s*-\s*(?P<k>{NUMBER})\s*\)|\(\s*(?P<base2>{IDENT})\s*-\s*(?P<k2>{NUMBER})\s*\)\s*\+\s*(?P<right>{IDENT})"
    ));
    let first = |m: &[Option<usize>], a: &str, b: &str| -> S {
        let ga = m[2 * sum.names[a]].map(|_| group(&clean, m, sum.names[a]).to_vec());
        ga.unwrap_or_else(|| group(&clean, m, sum.names[b]).to_vec())
    };
    let region = slice(&clean, opening, end);
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&sum, &clean, opening, end) {
        let base = first(&hit, "base", "base2");
        let k = first(&hit, "k", "k2");
        let other = first(&hit, "left", "right");
        let declared = re_m(&format!(
            r"^[ \t]*(?P<type>(?:const\s+)?[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?)\s*\*\s*{}\s*;",
            st(&escape(&base))
        ));
        let Some(d) = declared.search(region, 0) else { continue };
        let hs = hit[0].unwrap();
        let line = clean[opening..hs].iter().rposition(|&c| c == '\n').map_or(0, |i| opening + i + 1);
        let semi = clean[hit[1].unwrap()..].iter().position(|&c| c == ';').map(|i| hit[1].unwrap() + i);
        let statement: &[char] = match semi {
            Some(i) => slice(&clean, line, i + 1),
            None => &[],
        };
        if re(r"\s*(?:for|while|if|do|return|switch|else)\b").match_at(statement, 0).is_some()
            || re(r"[^=!<>]=(?!=)").search(statement, 0).is_none()
        {
            continue;
        }
        let rest = slice_from(source, line);
        let indent_end = rest.iter().position(|&c| c != ' ' && c != '\t').unwrap_or(rest.len());
        let indent = &rest[..indent_end];
        let ty = group(region, &d, declared.names["type"]);
        let kind = ty.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).map(st).collect::<Vec<_>>().join(" ");
        let decl_at = opening + d[1].unwrap();
        let mut text: S = slice(source, 0, decl_at).to_vec();
        text.extend(cs(&format!("\n    {kind} *__repair_offset;")));
        text.extend_from_slice(slice(source, decl_at, line));
        text.extend_from_slice(indent);
        text.extend(cs(&format!("__repair_offset = {} - {};\n", st(&base), st(&k))));
        text.extend_from_slice(slice(source, line, hs));
        text.extend_from_slice(&other);
        text.extend(cs(" + __repair_offset"));
        text.extend_from_slice(slice_from(source, hit[1].unwrap()));
        if !result.iter().any(|r| r.1 == text) {
            result.push((cs(FAMILY), text));
        }
        if result.len() >= 3 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_base_local_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
