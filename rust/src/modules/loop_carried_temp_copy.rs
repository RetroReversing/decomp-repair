//! loop_carried_temp_copy.py: a loop's next value read into a temporary that is only copied into the loop variable on the
//! arm that continues. `variants` has no arch parameter (the registry restricts it to mips). `None`: a c_scan helper
//! would raise in Python (an index outside the text), so the caller keeps the Python.
use super::c_scan::{close, enclosing_block, header_before};
use super::jutil::*;
use super::{cs, csource, escape, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::HashSet;

const FAMILY: &str = "loop_carried_temp_copy";
const ID: &str = r"[A-Za-z_]\w*";

fn pattern() -> Regex {
    let p = format!(
        r"(?P<def>(?<![\w.>])(?P<t>{ID})\s*=\s*(?P<e>[^;{{}}=]+?)\s*;)(?P<mid>(?:[^;{{}}]*;)*?)(?P<ws>\s*)if\s*\(\s*(?:(?P=t)\s*==\s*0\s*\)\s*\{{\s*\}}\s*else\s*\{{\s*(?P<v>{ID})\s*=\s*(?P=t)\s*;\s*continue\s*;\s*\}}|(?P=t)\s*(?:!=\s*0\s*)?\)\s*\{{\s*(?P<w>{ID})\s*=\s*(?P=t)\s*;\s*continue\s*;\s*\}})"
    );
    rx(&[&cs(&p)], 0)
}

fn mentions(text: &[char], name: &[char]) -> bool {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0).search(text, 0).is_some()
}

/// `_pure(expr, helpers)`: no `++`/`--` and no call but an identity helper's.
fn pure(expr: &[char], helpers: &HashSet<Vec<char>>) -> bool {
    if expr.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-']) {
        return false;
    }
    let call = rx(&[&cs(&format!(r"({ID})\s*\("))], 0);
    call.find_all(expr).iter().all(|m| helpers.contains(group(expr, m, 1).unwrap()))
}

fn uses(text: &[char], name: &[char]) -> usize {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0).find_all(text).len()
}

fn declarations(text: &[char], name: &[char]) -> usize {
    rx(&[&cs(r"\b[A-Za-z_]\w*[ \t*]+"), &escape(name), &cs(r"\s*;")], 0).find_all(text).len()
}

/// `_loop_end`: index just past the closing brace of the innermost loop around `at`, or -1. `None`: Python raises.
fn loop_end(clean: &[char], at: usize, lo: usize) -> Option<isize> {
    let head = rx(&[&cs(r"(?:\b(?:for|while)\s*\(.*\)|\bdo)$")], DOTALL);
    let mut block = enclosing_block(clean, at as isize, lo as isize)?;
    while block >= 0 {
        let header = header_before(clean, block)?;
        if head.search(&header, 0).is_some() {
            return Some(close(clean, block, &['{'], &['}'])? + 1);
        }
        block = enclosing_block(clean, block, lo as isize)?;
    }
    Some(-1)
}

fn identity_helpers(source: &[char]) -> HashSet<Vec<char>> {
    let re = rx(&[&cs(&format!(r"\binline\s+static\s+\w+\s+({ID})\s*\(\s*\w+\s+(\w+)\s*\)\s*\{{\s*return\s+\2\s*;\s*\}}"))], 0);
    re.find_all(source).iter().map(|m| group(source, m, 1).unwrap().to_vec()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let helpers = identity_helpers(source);
    let re = pattern();
    let indent_re = rx(&[&cs(r"([ \t]*)$")], 0);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for hit in finditer(&re, &clean, opening as isize, span.1) {
        let t = named(&re, &clean, &hit, "t").unwrap();
        let e = csource::strip(named(&re, &clean, &hit, "e").unwrap());
        let v = named(&re, &clean, &hit, "v").or_else(|| named(&re, &clean, &hit, "w")).unwrap();
        let mid = named(&re, &clean, &hit, "mid").unwrap();
        if t == v || mentions(mid, t) || mentions(mid, v) || mentions(e, t) || !pure(e, &helpers) {
            continue;
        }
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if uses(sl(&clean, opening, span.1), t) != uses(&clean[hs..he], t) + declarations(sl(&clean, opening, span.1), t) {
            continue;
        }
        let end = loop_end(&clean, hs, opening)?;
        if end < 0 || mentions(sl(&clean, end as usize, span.1), v) {
            continue;
        }
        let indent = {
            let pre = &source[..hs];
            let m = indent_re.search(pre, 0).unwrap();
            group(pre, &m, 1).unwrap().to_vec()
        };
        let mut reads: Vec<Vec<char>> = vec![e.to_vec()];
        for helper in &helpers {
            let fm = rx(&[helper, &cs(r"\s*\((.*)\)\Z")], 0);
            if let Some(m) = fm.match_at(e, 0) {
                let inner = group(e, &m, 1).unwrap();
                if pure(inner, &helpers) {
                    reads.push(csource::strip(inner).to_vec());
                }
            }
        }
        let (ms, me) = named_span(&re, &hit, "mid").unwrap();
        let mid_text = &source[ms..me];
        let ws = named(&re, &clean, &hit, "ws").unwrap();
        for read in reads {
            let text = join(&[
                v, &cs(" = "), &read, &cs(";"), mid_text, ws, &cs("if ("), v, &cs(" != 0)\n"), &indent, &cs("{\n"), &indent,
                &cs("  continue;\n"), &indent, &cs("}"),
            ]);
            out.push((cs(FAMILY), join(&[&source[..hs], &text, &source[he..]])));
        }
    }
    Some(out.into_iter().filter(|(_, t)| t != source).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "loop_carried_temp_copy.variants" => Some(variants_out(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
