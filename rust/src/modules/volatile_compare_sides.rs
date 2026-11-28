//! volatile_compare_sides.py: a comparison of a plain value and a volatile read, with the read on the left: sides exchanged
//! and the operator mirrored. `variants(source, name)`.
use super::csource::{blank, find};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::{strip, sub};

type Text = Vec<char>;
const FAMILY: &str = "volatile_compare_sides";
const LIMIT: usize = 6;

fn has(t: &[char], word: &str) -> bool {
    let w: Vec<char> = word.chars().collect();
    t.windows(w.len()).any(|x| x == &w[..])
}
fn bad_prev(c: char) -> bool {
    matches!(c, '=' | '!' | '<' | '>')
}

/// `_python_left(clean, at, lo)`: where the left operand of an operator at `at` starts.
fn left(clean: &[char], at: usize, lo: usize) -> usize {
    let mut depth = 0;
    let mut j = at as isize - 1;
    while j >= lo as isize {
        let ju = j as usize;
        let ch = clean[ju];
        if ch == ')' {
            depth += 1;
        } else if ch == '(' {
            if depth == 0 {
                return ju + 1;
            }
            depth -= 1;
        } else if depth == 0 {
            let prev = clean[(ju as isize - 1).rem_euclid(clean.len() as isize) as usize];
            let pair = ju >= 1 && matches!((prev, ch), ('&', '&') | ('|', '|'));
            let eq = ch == '=' && !bad_prev(prev) && clean[ju + 1] != '=';
            if ",;{}?:".contains(ch) || pair || eq {
                return ju + 1;
            }
        }
        j -= 1;
    }
    lo
}

/// `_python_right(clean, at, hi)`: where the right operand of an operator ending at `at` stops.
fn right(clean: &[char], at: usize, hi: usize) -> usize {
    let mut depth = 0;
    for j in at..hi {
        let ch = clean[j];
        if ch == '(' {
            depth += 1;
        } else if ch == ')' {
            if depth == 0 {
                return j;
            }
            depth -= 1;
        } else if depth == 0 {
            let pair = j + 1 < clean.len() && matches!((ch, clean[j + 1]), ('&', '&') | ('|', '|'));
            let prev = clean[(j as isize - 1).rem_euclid(clean.len() as isize) as usize];
            let eq = ch == '=' && clean.get(j + 1) != Some(&'=') && !bad_prev(prev);
            if ",;{}?:".contains(ch) || pair || eq {
                return j;
            }
        }
    }
    hi
}

fn angle(t: &[char]) -> bool {
    sub(&re(r"->|<<|>>"), &[], t, 0).iter().any(|&c| c == '<' || c == '>')
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = s1.min(clean.len());
    let opening = (s0..hi).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let operator = re(r"(?<![<>=!\-])(<=|>=|<|>)(?![<>=])");
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)");
    let mut out: Vec<(String, Text)> = vec![];
    for op in finditer(&operator, &clean, opening, end) {
        let (os, oe) = (op[0].unwrap(), op[1].unwrap());
        let (left_start, right_end) = (left(&clean, os, opening + 1), right(&clean, oe, end));
        let (l, r) = (slice(&clean, left_start, os), slice(&clean, oe, right_end));
        if strip(l).is_empty()
            || strip(r).is_empty()
            || has(l, "volatile")
            || !has(r, "volatile")
            || call.search(l, 0).is_some()
            || effect.search(l, 0).is_some()
            || effect.search(r, 0).is_some()
            || angle(r)
            || angle(l)
        {
            continue;
        }
        let flipped = match (clean[os], oe - os) {
            ('<', 1) => ">",
            ('>', 1) => "<",
            ('<', _) => ">=",
            _ => "<=",
        };
        let mut repl: Text = strip(slice(source, oe, right_end)).to_vec();
        repl.push(' ');
        repl.extend(flipped.chars());
        repl.push(' ');
        repl.extend_from_slice(strip(slice(source, left_start, os)));
        let text = edit(source, &[(left_start, right_end, repl)]);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_compare_sides.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}
