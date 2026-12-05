//! bounded_sentinel_while.py: m2c's sentinel scan with a bound, written as the plain `while (A && B)` it stands for.
use super::c_scan::{close, normal};
use super::csource::{strip, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, span};
use super::{cs, rx};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;
const FAMILY: &str = "bounded_sentinel_while";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn paren_close(text: &[char], at: usize) -> isize {
    close(text, at as isize, &['('], &[')']).unwrap_or(-1)
}

/// `_strip_parens(text)`.
fn strip_parens(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && paren_close(&text, 0) == text.len() as isize - 1 {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// `_split_and(text)`: the two operands of a top-level `&` or `&&`, or `None`.
fn split_and(text: &[char]) -> Option<(Text, Text)> {
    let (mut depth, mut found, mut i) = (0i32, vec![], 0);
    while i < text.len() {
        let c = text[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '&' && depth == 0 {
            let width = if text.get(i + 1) == Some(&'&') { 2 } else { 1 };
            found.push((i, width));
            i += width;
            continue;
        }
        i += 1;
    }
    if found.len() != 1 {
        return None;
    }
    let (at, width) = found[0];
    Some((strip(&text[..at]).to_vec(), strip(&text[at + width..]).to_vec()))
}

/// `_at_zero(text, counter)`.
fn at_zero(text: &[char], counter: &[char]) -> Text {
    let value = sub(&re(&format!(r"(?<![\w.>]){}\b", st(counter))), text, &['0']);
    let value = sub(&re(r"\b0\s*\+\s*"), &value, &[]);
    let value = sub(&re(r"\s*\+\s*0\b(?![xX])"), &value, &[]);
    normal(&value).into_iter().filter(|&c| c != ' ').collect()
}

/// `variants(source, name)`. `None`: the Python raises (a bound like `010`, or an original that no longer splits).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let impure = re(r"\+\+|--|(?<![=!<>])=(?!=)|(?!sizeof\b)\b[A-Za-z_]\w*\s*\(|\bvolatile\b");
    let blocked = rx(&[&cs(r"\bgoto\b|\bcase\b|\bdefault\b|\bcontinue\b|\bbreak\b|^\s*[A-Za-z_]\w*\s*:(?!:)")], MULTILINE);
    let bound_re = re(&format!(r"\(?\s*({IDENT})\s*<\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)?\Z"));
    let inner_re = rx(&[&cs(&format!(r"\s*(?:({IDENT})\s*=\s*0\s*;\s*)?do\s*(\{{.*\}})\s*while\s*\((.*)\)\s*;\s*\Z"))], DOTALL);
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let opening = hit[1].unwrap() - 1;
        let closing = paren_close(clean, opening);
        if closing < 0 {
            continue;
        }
        let closing = closing as usize;
        let Some(block) = re(r"\s*\{").match_at(slice(clean, closing + 1, clean.len()), 0) else { continue };
        let block_open = closing + block[1].unwrap();
        let block_close = close(clean, block_open as isize, &['{'], &['}']).unwrap_or(-1);
        if block_close < 0 {
            continue;
        }
        let block_close = block_close as usize;
        if re(r"\s*else\b").match_at(slice(clean, block_close + 1, clean.len()), 0).is_some() {
            continue;
        }
        let region = slice(clean, block_open + 1, block_close);
        let Some(inner) = inner_re.match_at(region, 0) else { continue };
        let (b0, b1) = span(&inner, 2);
        let body_start = block_open + 1 + b0;
        let body_end = close(clean, body_start as isize, &['{'], &['}']).unwrap_or(-1);
        if body_end != (block_open + b1) as isize {
            continue;
        }
        let body_end = body_end as usize;
        let (t0, t1) = span(&inner, 3);
        let test = slice(clean, block_open + 1 + t0, block_open + 1 + t1);
        let Some((sentinel, bound)) = split_and(strip(test)) else { continue };
        if impure.search(test, 0).is_some() || blocked.search(slice(clean, body_start, body_end), 0).is_some() {
            continue;
        }
        let Some(limit) = bound_re.match_at(&bound, 0) else { continue };
        let digits = group(&bound, &limit, 2);
        let value = if digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X') {
            py_int(digits, 16)?
        } else if digits.iter().all(|&c| c == '0') {
            0
        } else if digits[0] == '0' {
            return None;
        } else {
            py_int(digits, 10)?
        };
        if value <= 0 {
            continue;
        }
        let counter = group(&bound, &limit, 1).to_vec();
        if inner[2].is_some() && group(region, &inner, 1) != counter.as_slice() {
            continue;
        }
        let guard = slice(clean, opening + 1, closing);
        if impure.search(guard, 0).is_some() || at_zero(&strip_parens(guard), &counter) != at_zero(&strip_parens(&sentinel), &counter) {
            continue;
        }
        let mut start = hit[0].unwrap();
        if inner[2].is_none() {
            let before = re(&format!(r"(?<![\w.>]){}\s*=\s*0\s*;\s*$", st(&counter))).search(slice(clean, part.opening, start), 0);
            let Some(before) = before else { continue };
            start = part.opening + before[0].unwrap();
        }
        let original = slice(source, block_open + 1 + t0, block_open + 1 + t1);
        let (first, second) = split_and(strip(original))?;
        let mut lp = counter.clone();
        lp.extend(cs(" = 0; while ("));
        lp.extend(first);
        lp.extend(cs(" && "));
        lp.extend(second);
        lp.extend(cs(") "));
        lp.extend_from_slice(slice(source, body_start, body_end + 1));
        result.push((FAMILY.to_string(), edit(source, &[(start, block_close + 1, lp)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bounded_sentinel_while.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
