//! address_param_copy_repairs.py: a parameter whose address a call took, read once into a local before its later uses.
//! `variants(source, name)` returns `[(family, new_source)]`; where Python raises (`close` never closes the innermost
//! block and it is then compared with `None`) it answers `None`, which the dispatch hands back (`ni`).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from};
use super::wave3_m_util::strip;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "address_param_copy";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn rfind(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    (lo..hi.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_block_of(clean, at, opening, end)`: the innermost `{...}` holding `at`; `None` when its brace never closes (Python raises).
fn block_of(clean: &[char], at: usize, opening: usize, end: usize) -> Option<(usize, usize)> {
    let mut depth = 0;
    let mut i = at as isize;
    while i >= opening as isize {
        match clean.get(i as usize) {
            Some('}') => depth += 1,
            Some('{') => {
                if depth == 0 {
                    return close(clean, i as usize, '{', '}').map(|e| (i as usize, e));
                }
                depth -= 1;
            }
            _ => {}
        }
        i -= 1;
    }
    Some((opening, end))
}

/// `variants(source, name)`; `None`: Python raises for this input.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let opening = (s0..hi).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let signature = &clean[s0..opening];
    let tail: &[char] = match signature.iter().rposition(|&c| c == '(') {
        Some(p) => &signature[p..],
        None => &signature[signature.len().saturating_sub(1)..],
    };
    let mut params: Vec<(Text, Text)> = vec![];
    let pr = re(&format!(
        r"(?:^|[(,])\s*((?:unsigned\s+|signed\s+)?{IDENT}(?:\s*\*+)?)\s*\**\s*({IDENT})\s*(?=[,)])"
    ));
    for m in finditer(&pr, tail, 0, tail.len()) {
        let kind = strip(group(tail, &m, 1)).to_vec();
        let name = group(tail, &m, 2).to_vec();
        match params.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1 = kind,
            None => params.push((name, kind)),
        }
    }
    let body = &clean[opening..end];
    let mut result = vec![];
    for (param, kind) in &params {
        let p = st(param);
        let Some(taken) = re(&format!(r"(?&)\s*{p}\b")).search(body, 0) else { continue };
        let from = opening + taken[1].unwrap();
        let after = clean[from.min(clean.len())..].iter().position(|&c| c == ';').map_or(0, |i| from + i + 1);
        let uses: Vec<usize> = finditer(&re(&format!(r"(?<![\w.&>]){p}\b(?!\s*=(?!=))")), body, 0, body.len())
            .iter()
            .map(|m| opening + m[0].unwrap())
            .filter(|&u| u >= after)
            .collect();
        let rest = slice(&clean, after, end);
        if uses.len() < 2
            || re(&format!(r"(?<![\w.>]){p}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(rest, 0).is_some()
            || re(&format!(r"(?&)\s*{p}\b")).search(rest, 0).is_some()
        {
            continue;
        }
        let block = block_of(&clean, uses[0], opening, end)?;
        if uses.iter().any(|&u| !(block.0 < u && u < block.1)) {
            continue;
        }
        let start = rfind(&clean, ';', block.0, uses[0])
            .max(rfind(&clean, '{', block.0, uses[0] + 1))
            .max(rfind(&clean, '}', block.0, uses[0]))
            + 1;
        let line_start = (rfind(source, '\n', 0, uses[0]) + 1) as usize;
        if (start as usize) < line_start && !strip(&clean[start as usize..line_start]).is_empty() {
            continue;
        }
        let indent: Text = source[line_start..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let local: Text = format!("__repair_{p}").chars().collect();
        let mut text = source.to_vec();
        for &u in uses.iter().rev() {
            let mut t = text[..u].to_vec();
            t.extend_from_slice(&local);
            t.extend_from_slice(slice_from(&text, u + param.len()));
            text = t;
        }
        let mut t = text[..line_start].to_vec();
        t.extend_from_slice(&indent);
        t.extend_from_slice(&local);
        t.extend(" = ".chars());
        t.extend_from_slice(param);
        t.extend(";\n".chars());
        t.extend_from_slice(&text[line_start..]);
        text = t;
        let body_at = text[s0..].iter().position(|&c| c == '{').map_or(0, |i| s0 + i + 1);
        let mut t = text[..body_at].to_vec();
        t.extend("\n    ".chars());
        t.extend_from_slice(kind);
        t.push(' ');
        t.extend_from_slice(&local);
        t.push(';');
        t.extend_from_slice(&text[body_at..]);
        result.push((FAMILY.to_string(), t));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "address_param_copy_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
