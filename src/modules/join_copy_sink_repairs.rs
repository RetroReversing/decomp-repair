//! join_copy_sink_repairs.py: m2c's copy before a nested guard, sunk into the arms the source wrote it in.
//! Complete for every argument (the Python never raises).
use super::csource::{blank, find, splitlines_keep};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice};
use super::wave3_m_util::fullmatch;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "join_copy_sink";

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { rstrip(lstrip(t)) }
/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let words: Vec<String> = t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(g).collect();
    cs(&words.join(" "))
}

/// `_condition`: the stripped text inside the `(` at `at` and the index after its `)`.
fn condition(clean: &[char], source: &[char], at: usize) -> Option<(Text, usize)> {
    let end = close(clean, at, '(', ')')?;
    Some((strip(&source[at + 1..end - 1]).to_vec(), end))
}

fn joined(cond: &[char]) -> Text {
    let mut depth = 0i64;
    for m in finditer(&re(r"[()]|\|\||\?"), cond, 0, cond.len()) {
        let tok = &cond[m[0].unwrap()..m[1].unwrap()];
        depth += (tok == ['(']) as i64 - (tok == [')']) as i64;
        if depth == 0 && tok != ['('] && tok != [')'] {
            return [&cs("(")[..], cond, &cs(")")[..]].concat();
        }
    }
    cond.to_vec()
}

fn zero_copy(before: &[char], early: &[char], joined: &[char]) -> bool {
    let first = fullmatch(&[&cs(r"(\w+) = 0;")], 0, early);
    let second = fullmatch(&[&cs(r"(\w+) = (\w+);")], 0, joined);
    let (Some(f), Some(s)) = (first, second) else { return false };
    if early[f[2].unwrap()..f[3].unwrap()] != joined[s[2].unwrap()..s[3].unwrap()] { return false; }
    let x = g(&joined[s[4].unwrap()..s[5].unwrap()]);
    re(&format!(r"\b{x}\s*=\s*0\s*;\s*$")).search(before, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut result = vec![];
    let region = slice(&clean, span.0, span.1);
    for guard in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let at = span.0 + guard[0].unwrap();
        let Some((outer, after)) = condition(&clean, source, span.0 + guard[1].unwrap() - 1) else { continue };
        if outer.is_empty() { continue; }
        let Some(block) = re(r"\s*\{").match_at(&clean, after) else { continue };
        let block_open = block[1].unwrap() - 1;
        let Some(block_end) = close(&clean, block_open, '{', '}') else { continue };
        let Some(other) = re(r"\s*else\s*\{").match_at(&clean, block_end) else { continue };
        let other_open = other[1].unwrap() - 1;
        let Some(other_end) = close(&clean, other_open, '{', '}') else { continue };
        let Some(first) = re(r"\s*([^;{}]+;)\s*if\s*\(").match_at(&clean, block_open + 1) else { continue };
        let Some((inner, inner_after)) = condition(&clean, source, first[1].unwrap() - 1) else { continue };
        if inner.is_empty() { continue; }
        let Some(inner_block) = re(r"\s*\{").match_at(&clean, inner_after) else { continue };
        let inner_open = inner_block[1].unwrap() - 1;
        let Some(inner_end) = close(&clean, inner_open, '{', '}') else { continue };
        if !strip(slice(&clean, inner_end, block_end - 1)).is_empty() { continue; }
        let upto = &clean[..inner_end - 1];
        let Some(jump) = re(r"\bgoto\s+(\w+)\s*;\s*$").search(upto, inner_open) else { continue };
        let label = g(&clean[jump[2].unwrap()..jump[3].unwrap()]);
        let upto2 = &clean[..other_end - 1];
        if other_open + 1 > upto2.len() { continue; }
        let Some(landing) = re(&format!(r"\s*{label}:\s*([^;{{}}]+;)\s*$")).match_at(upto2, other_open + 1) else { continue };
        let copy = squeeze(&clean[first[2].unwrap()..first[3].unwrap()]);
        let joined_copy = squeeze(&clean[landing[2].unwrap()..landing[3].unwrap()]);
        if joined_copy != copy && !zero_copy(&clean[..at], &copy, &joined_copy) { continue; }
        if re(&format!(r"\bgoto\s+{label}\s*;")).find_all(region).len() != 1 { continue; }
        let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let ind: Text = clean[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let body = rstrip(&source[inner_open + 1..jump[0].unwrap()]);
        let prefix: Text = [&ind[..], &cs("        ")[..]].concat();
        let mut shifted: Text = vec![];
        for l in splitlines_keep(body) {
            if l.starts_with(&prefix) { shifted.extend_from_slice(&l[4..]); } else { shifted.extend_from_slice(l); }
        }
        let text = g(&squeeze(&source[landing[2].unwrap()..landing[3].unwrap()]));
        let i = g(&ind);
        let replacement = format!("if ({} && {}) {{{}\n{i}    {text}\n{i}}} else {{\n{i}    {text}\n{i}}}",
            g(&joined(&outer)), g(&joined(&inner)), g(rstrip(&shifted)));
        result.push((cs(FAMILY), [&source[..at], &cs(&replacement)[..], &source[other_end..]].concat()));
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_copy_sink_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
