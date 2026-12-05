//! invariant_shift_local.py: a loop-invariant `1 << n` or `(1 << n) - 1` named once, in the block that opens the loop.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, re, rstrip, lstrip, slice, slice_from, Edit};
use super::wave3_m_util::{grp, strip};
use super::cs;
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "invariant_shift_local";

fn mask_re() -> Regex {
    re(&format!(r"\(\s*1\s*<<\s*(?P<x>{IDENT})\s*\)\s*-\s*1\b"))
}

fn bit_re() -> Regex {
    re(&format!(r"(?<![\w<])1\s*<<\s*(?P<x>{IDENT})\b"))
}

/// `_loops(clean, begin, end)`: `(start, body_open, body_close, stop)` of every braced loop in `[begin, end)`.
pub fn loops(clean: &[char], begin: usize, end: usize) -> Vec<(usize, usize, usize, usize)> {
    let region = slice(clean, begin, end);
    let mut out = vec![];
    for hit in re(r"\bdo\s*\{").find_all(region) {
        let opening = begin + hit[1].unwrap() - 1;
        let closing = close(clean, opening, '{', '}');
        let tail = closing.and_then(|c| re(r"\s*while\s*\(").match_at(slice(clean, c, end), 0));
        let (Some(closing), Some(tail)) = (closing, tail) else { continue };
        if let Some(stop) = close(clean, closing + tail[1].unwrap() - 1, '(', ')') {
            out.push((begin + hit[0].unwrap(), opening, closing - 1, stop));
        }
    }
    for hit in re(r"\b(?:while|for)\s*\(").find_all(region) {
        let opening = begin + hit[1].unwrap() - 1;
        let after = close(clean, opening, '(', ')');
        let brace = after.and_then(|a| re(r"\s*\{").match_at(slice(clean, a, end), 0));
        let (Some(after), Some(brace)) = (after, brace) else { continue };
        let body = after + brace[1].unwrap() - 1;
        if let Some(closing) = close(clean, body, '{', '}') {
            out.push((begin + hit[0].unwrap(), body, closing - 1, closing));
        }
    }
    out
}

pub fn assigned(text: &[char], name: &[char]) -> bool {
    let n: String = name.iter().collect();
    re(&format!(
        r"\b{n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|\b{n}\s*(?:\+\+|--)|(?:\+\+|--)\s*{n}\b|(?<![&\w])&\s*{n}\b"
    ))
    .search(text, 0)
    .is_some()
}

/// `_block_open(clean, at, floor)`: the `{` of the block that contains `at`.
fn block_open(clean: &[char], at: usize, floor: usize) -> Option<usize> {
    let mut depth = 0;
    let mut pos = at as isize - 1;
    while pos >= floor as isize {
        let c = clean[pos as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                return Some(pos as usize);
            }
            depth -= 1;
        }
        pos -= 1;
    }
    None
}

fn nows(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let lps = loops(clean, part.opening + 1, part.end);
    let mask = mask_re();
    let mut found = vec![];
    for (kind, pattern) in [("mask", &mask), ("bit", &bit_re())] {
        let mut seen: Vec<Text> = vec![];
        for hit in finditer(pattern, clean, part.opening + 1, part.end) {
            let x = grp(clean, &hit, 1).unwrap().to_vec();
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            let text = nows(&clean[hs..he]);
            if seen.contains(&text) {
                continue;
            }
            seen.push(text.clone());
            let mut enclosing: Vec<_> = lps.iter().filter(|lp| lp.0 <= hs && hs < lp.3).collect();
            enclosing.sort_by_key(|lp| lp.0);
            let Some(chosen) = enclosing.into_iter().find(|lp| !assigned(slice(clean, lp.0, lp.3), &x)) else { continue };
            let Some(opening) = block_open(clean, chosen.0, part.opening) else { continue };
            if assigned(slice(clean, opening + 1, chosen.0), &x) {
                continue;
            }
            let mut word = format!("inv_{kind}");
            while re(&format!(r"\b{word}\b")).search(clean, 0).is_some() {
                word.push('_');
            }
            let mut expression: Text = strip(&clean[hs..he]).to_vec();
            if kind == "bit" {
                expression = cs(&format!("1 << {}", x.iter().collect::<String>()));
            }
            let mut ed: Text = cs(&format!(" u32 {word} = "));
            ed.extend(expression);
            ed.push(';');
            let mut edits: Vec<Edit> = vec![(opening + 1, opening + 1, ed)];
            let mut count = 0;
            for inner in finditer(pattern, clean, chosen.0, chosen.3) {
                let (is, ie) = (inner[0].unwrap(), inner[1].unwrap());
                if nows(&clean[is..ie]) != text {
                    continue;
                }
                if kind == "bit" {
                    let lo = chosen.0.max(is.saturating_sub(1));
                    let hi = (ie + 8).min(clean.len());
                    if lo <= hi && mask.search(&clean[..hi], lo).is_some() {
                        continue;
                    }
                }
                let (mut start, mut stop) = (is, ie);
                let before = rstrip(slice(clean, 0, start));
                let after = lstrip(slice_from(clean, stop));
                if before.last() == Some(&'(') && after.first() == Some(&')')
                    && re(r"[\w)\]]\s*$").search(&before[..before.len() - 1], 0).is_none()
                {
                    start = before.len() - 1;
                    stop += (clean.len().saturating_sub(stop) - after.len()) + 1;
                }
                edits.push((start, stop, cs(&word)));
                count += 1;
            }
            if count > 0 {
                found.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "invariant_shift_local.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
