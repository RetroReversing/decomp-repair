//! arm_value_sink.py: a value computed before an `if`/`else` whose else arm overwrites it with a constant, moved into the then arm.
use super::c_scan::close;
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const FAMILY: &str = "arm_value_sink";
type S = Vec<char>;

fn effect() -> Regex {
    rx(&[&cs(r"[A-Za-z_]\w*\s*\(|\+\+|--|\bvolatile\b|(?<![=!<>])=(?!=)")], 0)
}

fn names_var(v: &[char], t: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])"), &escape(v), &cs(r"\b")], 0).search(t, 0).is_some()
}

/// `_statement_end(clean, at)`: `(end, at)` with `end` just past the statement or block at `at` (after whitespace), or -1.
fn statement_end(clean: &[char], at: usize) -> (isize, usize) {
    let mut at = at;
    while at < clean.len() && py_isspace(clean[at]) {
        at += 1;
    }
    if at >= clean.len() {
        return (-1, at);
    }
    if clean[at] == '{' {
        let end = close(clean, at as isize, &cs("{"), &cs("}")).unwrap();
        return (if end >= 0 { end + 1 } else { -1 }, at);
    }
    match (at..clean.len()).find(|&i| clean[i] == ';') {
        Some(e) => (e as isize + 1, at),
        None => (-1, at),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let view = &clean[..hi.min(clean.len())];
    let assign = rx(&[&cs(r"(?<![\w.>])(?P<v>[A-Za-z_]\w*)\s*=\s*(?P<e>[^;{}=][^;{}]*);\s*(?P<if>if)\s*\(")], 0);
    let else_arm = rx(
        &[&cs(r"\s*else\s*(?P<open>\{)?\s*(?P<v>[A-Za-z_]\w*)\s*=\s*(?P<k>(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*|[A-Za-z_]\w*)\s*;\s*(?(open)\})")],
        0,
    );
    let eff = effect();
    let mut out = vec![];
    let (mut pos, mut adv) = (lo, false);
    while let Some(p) = assign.search_from(view, pos, adv) {
        let (ps, pe) = (p[0].unwrap(), p[1].unwrap());
        adv = pe == ps;
        pos = pe;
        let v = &view[p[2].unwrap()..p[3].unwrap()];
        let expr = &view[p[4].unwrap()..p[5].unwrap()];
        let if_at = p[6].unwrap();
        if eff.search(expr, 0).is_some() || names_var(v, expr) {
            continue;
        }
        let Some(opening) = (ps..pe).rev().find(|&i| clean[i] == '(') else { continue };
        let shut = close(&clean, opening as isize, &cs("("), &cs(")")).unwrap();
        if shut < 0 {
            continue;
        }
        let cond = &clean[opening + 1..shut as usize];
        if eff.search(cond, 0).is_some() || names_var(v, cond) {
            continue;
        }
        let (end, then_at) = statement_end(&clean, shut as usize + 1);
        if end < 0 {
            continue;
        }
        let end = end as usize;
        let Some(other) = else_arm.match_at(&clean, end) else { continue };
        if clean[other[4].unwrap()..other[5].unwrap()] != *v {
            continue;
        }
        let then = &source[then_at..end];
        let body = if then.first() == Some(&'{') { &then[1..then.len() - 1] } else { then };
        if names_var(v, body) {
            continue;
        }
        let mut new_then = cs("{ ");
        new_then.extend_from_slice(v);
        new_then.extend(cs(" = "));
        new_then.extend_from_slice(strip(expr));
        new_then.extend(cs("; "));
        new_then.extend_from_slice(strip(body));
        new_then.extend(cs(" }"));
        let mut edited = source[..ps].to_vec();
        edited.extend_from_slice(&source[if_at..then_at]);
        edited.extend(new_then);
        edited.extend_from_slice(&source[end..]);
        out.push((cs(FAMILY), edited));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_value_sink.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
