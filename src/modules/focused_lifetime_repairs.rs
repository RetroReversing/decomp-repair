//! focused_lifetime_repairs.py: small evaluation/lifetime alternatives; no assumed registers or forced machine code.
//! Nothing is left to Python (a literal too large for an `i128` is above the `0x7fffffff` bound, as in Python).
use super::csource::strip;
use super::cs;
use super::integer_repair_support::{edit, integer, locals_for, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};

type S = Vec<char>;
const LIMIT: usize = 12;

fn st(x: &[char]) -> String { x.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let mut result: Vec<(S, S)> = vec![];
    let mut add = |family: &str, start: usize, end: usize, replacement: S| {
        let candidate = edit(source, &[(start, end, replacement)]);
        let item = (cs(family), candidate);
        if result.len() < LIMIT && !result.contains(&item) {
            result.push(item);
        }
    };
    let body = part.body();
    let base = part.opening + 1;
    let mut scratch = String::from("repair_store_value");
    while re(&format!(r"\b{scratch}\b")).search(&part.clean, 0).is_some() {
        scratch.push('_');
    }
    let store = re(&format!(r"\b{IDENT}\s*->\s*{IDENT}\s*=\s*({NUMBER})\s*;"));
    for hit in store.find_all(body) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (start, end) = (base + hs, base + he);
        let num = group(body, &hit, 1);
        match integer(num) {
            Some(v) if 0 < v && v <= 0x7fffffff => {}
            Some(_) => continue,
            None => continue,
        }
        let prefix = rstrip(slice(&part.clean, base, start));
        if let Some(&c) = prefix.last() {
            if !";{}".contains(c) {
                continue;
            }
        }
        let statement = slice(source, start, end);
        let (vs, ve) = (hit[2].unwrap() - hs, hit[3].unwrap() - hs);
        let mut s2: S = slice(statement, 0, vs).to_vec();
        s2.extend(cs(&scratch));
        s2.extend_from_slice(slice(statement, ve, statement.len()));
        add("store_value_lifetime", start, end, cs(&format!("{{ int {scratch} = {}; {} }}", st(num), st(&s2))));
    }
    let locals = locals_for(&part);
    let find_local = |n: &[char]| locals.iter().rev().find(|d| d.name(&part) == n);
    let chain = re(&format!(r"\b({IDENT})\s*=\s*({IDENT})\s*=\s*([^;{{}}]+?)(?=;|\)\s*(?:[<>!=]|\)))"));
    let shift = re(&format!(r"(?:{IDENT}(?:\[\s*{NUMBER}\s*\])?\s*<<\s*(?:[1-9]|[12][0-9]|3[01]))\Z"));
    for hit in finditer(&chain, body, 0, body.len()) {
        let (n1, n2) = (group(body, &hit, 1), group(body, &hit, 2));
        let (Some(a), Some(b)) = (find_local(n1), find_local(n2)) else { continue };
        if a.type_(&part) != b.type_(&part) || n1 == n2 {
            continue;
        }
        let expr = strip(group(body, &hit, 3));
        if shift.match_at(expr, 0).is_none() {
            continue;
        }
        add(
            "assignment_chain_lifetime",
            base + hit[0].unwrap(),
            base + hit[1].unwrap(),
            cs(&format!("({} = {}, {} = {})", st(n2), st(expr), st(n1), st(n2))),
        );
    }
    let pointer = re(&format!(r"\b({IDENT}\s*->\s*{IDENT})\s*\+\s*({IDENT})\b(?=\s*[;,)])"));
    for hit in finditer(&pointer, body, 0, body.len()) {
        let prefix = rstrip(slice(&part.clean, base, base + hit[0].unwrap()));
        if let Some(&c) = prefix.last() {
            if !"=(,;{}".contains(c) {
                continue;
            }
        }
        add(
            "pointer_index_order",
            base + hit[0].unwrap(),
            base + hit[1].unwrap(),
            cs(&format!("({} + {})", st(group(body, &hit, 2)), st(group(body, &hit, 1)))),
        );
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "focused_lifetime_repairs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
