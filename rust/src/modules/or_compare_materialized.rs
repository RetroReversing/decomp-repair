//! or_compare_materialized.py: a comparison that is one side of a bitwise `|`, stored in a local where it stands.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, lstrip, re, rstrip};

type Text = Vec<char>;

const FAMILY: &str = "or_compare_materialized";
const LIMIT: usize = 6;

/// `_depth_zero`: `text` with everything inside brackets blanked.
fn depth_zero(text: &[char]) -> Text {
    let (mut out, mut depth) = (vec![], 0i64);
    for &c in text {
        if c == ')' || c == ']' {
            depth -= 1;
        }
        out.push(if depth <= 0 { c } else { ' ' });
        if c == '(' || c == '[' {
            depth += 1;
        }
    }
    out
}

/// `_is_comparison`.
fn is_comparison(inner: &[char]) -> bool {
    let top = depth_zero(inner);
    if re(r"&&|\|\||[?,]|(?<![<>=!])=(?!=)").search(&top, 0).is_some() {
        return false;
    }
    re(r"(?<![<>\-])(?:<=|>=|==|!=|<(?!<)|>(?!>))").find_all(&top).len() == 1 && re(r"(?<!\|)\|(?!\|)|\^").search(&top, 0).is_none()
}

/// `_beside_or`.
fn beside_or(clean: &[char], start: usize, end: usize) -> bool {
    let before = rstrip(&clean[..start]);
    let after = lstrip(&clean[end..]);
    (before.last() == Some(&'|') && !(before.len() >= 2 && before[before.len() - 2] == '|'))
        || (after.first() == Some(&'|') && !matches!(after.get(1), Some('|') | Some('=')))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut sites: Vec<(usize, usize)> = vec![];
    for condition in re(r"\b(?:if|while)\s*\(").find_all(&clean[opening..end]) {
        let first = opening + condition[1].unwrap() - 1;
        let Some(last) = close_paren(&clean, first) else { continue };
        let mut at = first + 1;
        while at + 1 < last {
            if clean[at] == '(' {
                if let Some(stop) = close_paren(&clean, at) {
                    if is_comparison(&clean[at + 1..stop - 1]) && beside_or(&clean, at, stop) && !sites.contains(&(at, stop)) {
                        sites.push((at, stop));
                    }
                }
            }
            at += 1;
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let mut names: Vec<String> = vec![];
    let mut n = 1;
    while names.len() < sites.len() {
        let candidate = if n == 1 { "truth".to_string() } else { format!("truth{n}") };
        n += 1;
        if re(&format!(r"\b{candidate}\b")).search(&clean, 0).is_none() {
            names.push(candidate);
        }
    }
    let build = |chosen: &[usize]| -> Text {
        let mut text = source.to_vec();
        let mut order = chosen.to_vec();
        order.sort();
        for &index in order.iter().rev() {
            let (at, stop) = sites[index];
            let mut piece: Text = format!("({} = ", names[index]).chars().collect();
            piece.extend_from_slice(&source[at..stop]);
            piece.push(')');
            let mut t = text[..at].to_vec();
            t.extend(piece);
            t.extend_from_slice(&text[stop..]);
            text = t;
        }
        let declarations: String = chosen.iter().map(|&i| format!("\n    int {};", names[i])).collect();
        let mut out = text[..opening + 1].to_vec();
        out.extend(declarations.chars());
        out.extend_from_slice(&text[opening + 1..]);
        out
    };
    let mut choices: Vec<Vec<usize>> = (0..sites.len()).map(|i| vec![i]).collect();
    if sites.len() > 1 {
        choices.push((0..sites.len()).collect());
    }
    choices.iter().take(LIMIT).map(|c| (FAMILY.to_string(), build(c))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_compare_materialized.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
