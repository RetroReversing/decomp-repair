//! call_result_repairs.py: bounded hypotheses for narrowing call results at their comparison instead of in locals.
//! `variants(source, name)` answers the candidate sources, in order. Named groups of the Python patterns are numbered here
//! (`a` = 1, `b` = 2, `op` = 3); the matches are the same.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::Regex;

/// `IDENT`: the identifier pattern the module's regexes are built from.
pub const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

fn word_count(body: &[char], word: &str) -> usize {
    re(&format!(r"\b{word}\b")).find_all(body).len()
}

fn slice(t: &[char], m: &[Option<usize>], k: usize) -> Vec<char> {
    t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec()
}

/// `variants(source, name)`: sources where two isolated `u8`/`u16` locals holding call results are replaced by a
/// comparison of the calls cast to that type (Python returns a list of sources).
pub fn variants(source: &[char], name: &[char]) -> Vec<Vec<char>> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    // Python: `clean.find('{', a, b)` is -1 when there is no body; the empty-ish body then yields nothing.
    let Some(open) = clean[span.0..span.1].iter().position(|&c| c == '{') else { return vec![] };
    let opening = span.0 + open;
    let body = &clean[opening..span.1];
    if body.contains(&'#') || re(r"\bvolatile\b").search(body, 0).is_some() {
        return vec![];
    }
    let mut result = vec![];
    let declaration = re(&format!(r"\b(?:register\s+)?(u8|u16)\s+({IDENT})\s*,\s*({IDENT})\s*;"));
    for decl in declaration.find_all(body).into_iter().take(2) {
        let type_ = slice(body, &decl, 1);
        let left: String = slice(body, &decl, 2).iter().collect();
        let right: String = slice(body, &decl, 3).iter().collect();
        let is_u8 = type_.iter().copied().eq("u8".chars());
        let mask = if is_u8 { "(?:0[xX]0*[fF]{2}|255)" } else { "(?:0[xX]0*[fF]{4}|65535)" };
        let operand = |local: &str| format!(r"(?:\(\s*{local}\s*&\s*{mask}\s*\)|\b{local}\b)");
        let call = format!(r"{IDENT}\s*\(\s*\*?\s*{IDENT}\s*\)");
        let pattern = re(&format!(
            r"\b{left}\s*=\s*({call})\s*;\s*{right}\s*=\s*({call})\s*;\s*if\s*\(\s*{}\s*(>|<|==|!=|>=|<=)\s*{}\s*\)",
            operand(&left),
            operand(&right)
        ));
        let pairs = pattern.find_all(body);
        if pairs.is_empty() || pairs.len() > 4 {
            continue;
        }
        if [&left, &right].iter().any(|l| word_count(body, l) != 1 + 2 * pairs.len()) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(decl[0].unwrap(), decl[1].unwrap(), vec![])];
        let ty: String = type_.iter().collect();
        for pair in &pairs {
            let off = |k: usize| (pair[2 * k].unwrap() + opening, pair[2 * k + 1].unwrap() + opening);
            let (a0, a1) = off(1);
            let (b0, b1) = off(2);
            let a: String = source[a0..a1].iter().collect();
            let b: String = source[b0..b1].iter().collect();
            let op: String = slice(body, pair, 3).iter().collect();
            edits.push((pair[0].unwrap(), pair[1].unwrap(), cs(&format!("if (({ty}){a} {op} ({ty}){b})"))));
        }
        let mut candidate = source.to_vec();
        edits.sort();
        for (s, e, text) in edits.into_iter().rev() {
            let mut next = candidate[..opening + s].to_vec();
            next.extend(text);
            next.extend_from_slice(&candidate[opening + e..]);
            candidate = next;
        }
        result.push(candidate);
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |v| s(v))),
        _ => None,
    }
}
