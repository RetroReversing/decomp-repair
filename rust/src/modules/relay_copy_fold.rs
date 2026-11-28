//! relay_copy_fold.py: a value copied through a local that nothing reads afterwards: `v = e; w = v;` written `w = e;`.
//! Nothing is left to Python.
use super::cs;
use super::escape;
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use std::collections::BTreeSet;

type S = Vec<char>;
const FAMILY: &str = "relay_copy_fold";
const LIMIT: usize = 6;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile|goto)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let decl = re(&format!(r"(?<![\w*])(?:{INTEGER})\s+({IDENT})\s*[;=,]"));
    let region = slice(&part.clean, part.opening, part.end);
    let local: BTreeSet<S> = decl
        .find_all(region)
        .iter()
        .map(|m| group(region, m, 1).to_vec())
        .filter(|n| !address_taken(part.body(), n))
        .collect();
    let pair = re_m(&format!(
        r"(?:(?<=[;{{}}])|^)(?P<lead>[ \t]*)(?P<v>{IDENT})\s*=\s*(?P<e>[^;{{}}=]+?)\s*;(?P<gap>\s*)(?P<w>{IDENT})\s*=\s*(?P=v)\s*;"
    ));
    let call_or_step = re(&format!(r"(?<![\w.>]){IDENT}\s*\(|\+\+|--"));
    let assign = re(r"\s*=(?!=)");
    let n = |k: &str| pair.names[k];
    let mut results: Vec<(S, S)> = vec![];
    for m in finditer(&pair, &part.clean, part.opening, part.end) {
        let (v, w, e) = (group(&part.clean, &m, n("v")), group(&part.clean, &m, n("w")), group(&part.clean, &m, n("e")));
        if v == w || !local.contains(v) || !local.contains(w) || call_or_step.search(e, 0).is_some() {
            continue;
        }
        let word = |x: &[char]| re(&format!(r"(?<![\w.>]){}\b", escape(x).iter().collect::<String>()));
        if word(w).search(e, 0).is_some() {
            continue;
        }
        let rest = slice(&part.clean, m[1].unwrap(), part.end);
        if let Some(later) = word(v).search(rest, 0) {
            if assign.match_at(rest, later[1].unwrap()).is_none() {
                continue;
            }
        }
        let mut rep = w.to_vec();
        rep.extend(cs(" = "));
        rep.extend_from_slice(slice(source, m[2 * n("e")].unwrap(), m[2 * n("e") + 1].unwrap()));
        rep.push(';');
        let text = edit(source, &[(m[2 * n("v")].unwrap(), m[1].unwrap(), rep)]);
        if text != source && !results.iter().any(|r| r.1 == text) {
            results.push((cs(FAMILY), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "relay_copy_fold.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
