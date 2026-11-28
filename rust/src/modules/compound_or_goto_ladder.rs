//! compound_or_goto_ladder.py: an `if ((a && b) || c)` written as the branches themselves.
//! `None` (keep the Python): never.
use super::{cs, rx};
use crate::modules::c_scan::close;
use crate::modules::csource::{blank, find, strip};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 8;

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}

/// `_split(text, operator)`.
fn split(text: &[char], operator: &str, token: &Regex) -> Vec<Text> {
    let op = cs(operator);
    let (mut depth, mut begin, mut parts) = (0i64, 0usize, vec![]);
    for t in token.find_all(text) {
        let (s, e) = (t[0].unwrap(), t[1].unwrap());
        let found = &text[s..e];
        if found == ['('] || found == ['['] {
            depth += 1;
        } else if found == [')'] || found == [']'] {
            depth -= 1;
        } else if depth == 0 && (found == ['?'] || found == [',']) {
            return vec![];
        } else if depth == 0 && found == &op[..] {
            parts.push(text[begin..s].to_vec());
            begin = e;
        }
    }
    if parts.is_empty() {
        return vec![];
    }
    parts.push(text[begin..].to_vec());
    parts
}

/// `_bare(text)`.
fn bare(text: &[char]) -> Text {
    let mut text = strip(text);
    while text.first() == Some(&'(') && close(text, 0, &['('], &[')']) == Some(text.len() as isize - 1) {
        text = strip(&text[1..text.len() - 1]);
    }
    text.to_vec()
}

fn inverse(condition: &[char], compare: &Regex) -> Text {
    let cond: String = condition.iter().collect();
    let hit = compare.search(condition, 0);
    match hit {
        Some(h) if !cond.contains("->") => {
            let op: String = condition[h[4].unwrap()..h[5].unwrap()].iter().collect();
            let inv = match op.as_str() {
                "<" => ">=", ">=" => "<", ">" => "<=", "<=" => ">", "==" => "!=", _ => "==",
            };
            join(&[strip(&condition[h[2].unwrap()..h[3].unwrap()]), &cs(" "), &cs(inv), &cs(" "), strip(&condition[h[6].unwrap()..h[7].unwrap()])])
        }
        _ => join(&[&cs("!("), condition, &cs(")")]),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if !source.windows(2).any(|w| w == ['|', '|']) {
        return Some(vec![]);
    }
    let clean = blank(source);
    let if_re = re(r"\bif\s*\(");
    let else_re = re(r"\s*else\b");
    let kept = re(r"\b(?:case|default|static)\b|(?<![\w?])[A-Za-z_]\w*\s*:(?!:)");
    let token = re(r"[()\[\]?,]|&&|\|\|");
    let compare = re(r"^([^<>=!&|?]+?)\s*(<=|>=|==|!=|(?<![<>-])[<>](?![<>=]))\s*([^<>=!&|?]+)\Z");
    let limited = &clean[..span.1];
    let mut out = vec![];
    let mut pos = span.0;
    let mut number = 0;
    while let Some(m) = if_re.search(limited, pos) {
        pos = m[1].unwrap();
        number += 1;
        let mend = m[1].unwrap();
        let mstart = m[0].unwrap();
        let end = close(&clean, mend as isize - 1, &['('], &[')']).unwrap();
        if end < 0 {
            continue;
        }
        let end = end as usize;
        let sides = split(&clean[mend..end], "||", &token);
        if sides.len() != 2 {
            continue;
        }
        let rest = sl(&clean, end + 1, span.1);
        let lead = rest.iter().position(|&c| !py_isspace(c)).unwrap_or(rest.len());
        let opening = end + 1 + lead;
        if clean.get(opening) != Some(&'{') {
            continue;
        }
        let tail = close(&clean, opening as isize, &['{'], &['}']).unwrap();
        if tail < 0 {
            continue;
        }
        let tail = tail as usize;
        if else_re.match_at(&clean, tail + 1).is_some() || kept.search(&clean[..tail.max(opening)], opening).is_some() {
            continue;
        }
        let offset = mend + sides[0].len() + 2;
        let first = sl(source, mend, mend + sides[0].len());
        let second = sl(source, offset, end);
        let inner = bare(&blank(first));
        let pair = split(&inner, "&&", &token);
        if pair.len() != 2 {
            continue;
        }
        let text = bare(first);
        let a = bare(sl(&text, 0, pair[0].len()));
        let b = bare(sl(&text, pair[0].len() + 2, text.len()));
        let body = cs(&format!("ladder_body_{number}"));
        let done = cs(&format!("ladder_done_{number}"));
        let used = rx(&[&cs(r"\b(?:"), &body, &cs("|"), &done, &cs(r")\b")], 0);
        if used.search(&clean, 0).is_some() {
            continue;
        }
        let nl = cs("\n");
        let ladder = join(&[
            &cs("{\nif ("), &a, &cs(") {\nif ("), &b, &cs(") {\ngoto "), &body, &cs(";\n}\n}\n"),
            &cs("if ("), &inverse(&bare(second), &compare), &cs(") {\ngoto "), &done, &cs(";\n}\n"),
            &body, &cs(":\n"), &source[opening..tail + 1], &nl, &done, &cs(":;\n}"),
        ]);
        out.push((cs("compound_or_goto_ladder"), join(&[&source[..mstart], &ladder, &source[tail + 1..]])));
        if out.len() == LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_or_goto_ladder.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
