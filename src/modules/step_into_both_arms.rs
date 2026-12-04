//! step_into_both_arms.py: a cursor step written once in front of an `if`/`else` copied to the head of each arm.
//! Texts are `&[char]`, every index a code-point offset.
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::{cs, escape};

const FAMILY: &str = "step_into_both_arms";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn index_of(t: &[char], pat: &str, from: usize) -> Option<usize> {
    let p = cs(pat);
    (from..t.len()).find(|&i| t[i..].starts_with(&p))
}

/// `variants(source, name)`; `None`: Python's `str.index` would raise (no `if`/`(` after the step, which the
/// regex's lookahead rules out).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut out = vec![];
    let step_re = re_m(&format!(r"^([ \t]*)(({IDENT})(?:\+\+|--|[ \t]*[+-]=[ \t]*\w+)[ \t]*;)[ \t]*\n(?=[ \t]*if[ \t]*\()"));
    let first = source[sp.0..].iter().position(|&c| c == '{').map_or(0, |p| sp.0 + p);
    let all = finditer(&step_re, source, first, source.len());
    for step in all {
        let (s0, s1) = span(&step, 0);
        let (ind, stp, v) = (group(source, &step, 1), group(source, &step, 2), group(source, &step, 3));
        let if_at = index_of(source, "if", s1)?;
        let paren = index_of(source, "(", if_at)?;
        let Some(paren_end) = close(&clean, paren, '(', ')') else { continue };
        let v: String = v.iter().collect();
        if re(&format!(r"(?<![\w.>]){}\b", escape(&cs(&v)).iter().collect::<String>())).search(&clean[paren..paren_end], 0).is_some() { continue; }
        let Some(then_open) = re(r"\s*\{").match_at(&clean, paren_end) else { continue };
        let to = then_open[1].unwrap();
        let Some(then_end) = close(&clean, to - 1, '{', '}') else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(&clean, then_end) else { continue };
        let oe = other[1].unwrap();
        let mut inner = cs("\n");
        inner.extend_from_slice(ind);
        inner.extend(cs("    "));
        inner.extend_from_slice(stp);
        let mut child: Text = source[..s0].to_vec();
        child.extend_from_slice(&source[s1..to]);
        child.extend_from_slice(&inner);
        child.extend_from_slice(&source[to..oe]);
        child.extend_from_slice(&inner);
        child.extend_from_slice(&source[oe..]);
        out.push((FAMILY.to_string(), child));
        if out.len() >= LIMIT { break; }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "step_into_both_arms.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
