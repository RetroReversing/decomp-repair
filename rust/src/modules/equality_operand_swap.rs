//! equality_operand_swap.py: an equality test of two plain identifiers written the other way round.
use super::pattern_repairs::{group, re, span, IDENT};

const FAMILY: &str = "equality_operand_swap";
const LIMIT: usize = 12;

/// `variants(source, name, header='')`: `(family, child)` for each `if`/`while (a == b)` site, at most `LIMIT`.
pub fn variants(source: &[char]) -> Vec<(String, Vec<char>)> {
    let test = re(&format!(r"\b(?:if|while)\s*\(\s*({IDENT})\s*(==|!=)\s*({IDENT})\s*\)"));
    let keywords = ["sizeof", "return", "if", "while"];
    let mut out = vec![];
    for found in test.find_all(source) {
        let (a, b) = (group(source, &found, 1), group(source, &found, 3));
        let is_kw = |x: &[char]| keywords.iter().any(|k| k.chars().eq(x.iter().copied()));
        if a == b || is_kw(a) || is_kw(b) {
            continue;
        }
        let ((a0, a1), (b0, b1)) = (span(&found, 1), span(&found, 3));
        let mut child: Vec<char> = source[..a0].to_vec();
        child.extend_from_slice(b);
        child.extend_from_slice(&source[a1..b0]);
        child.extend_from_slice(a);
        child.extend_from_slice(&source[b1..]);
        out.push((FAMILY.to_string(), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "equality_operand_swap.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
