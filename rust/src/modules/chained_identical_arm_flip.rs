//! chained_identical_arm_flip.py: `if (C) { X } else if (D) { Y } else { Y }` written as one two-way branch, either
//! polarity. Complete.
use super::call_result_join_copy::{blocks, skip, statement_end};
use super::integer_repair_support::{edit, view};
use super::cs;
use super::pattern_repairs::{close, re, re_m};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "chained_identical_arm_flip";
const COLLAPSE_FAMILY: &str = "chained_identical_arm_collapse";

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

fn arm(clean: &[char], start: usize, limit: usize) -> Option<(Text, usize)> {
    let end = statement_end(clean, start, limit)?;
    let text = strip(&clean[start..end]);
    if text.first() == Some(&'{') && text.last() == Some(&'}') {
        return Some((text[1..text.len() - 1].to_vec(), end));
    }
    Some((text.to_vec(), end))
}

fn negate(condition: &[char]) -> Text {
    let condition = strip(condition);
    if condition.first() == Some(&'!') && condition.get(1) != Some(&'=') {
        let inner = strip(&condition[1..]);
        if inner.first() == Some(&'(') && close(inner, 0, '(', ')') == Some(inner.len()) {
            return strip(&inner[1..inner.len() - 1]).to_vec();
        }
        if re(r"[\w.>\-\[\]]+").match_at(inner, 0).map(|m| m[1].unwrap()) == Some(inner.len()) {
            return inner.to_vec();
        }
    }
    let mut out: Text = "!(".chars().collect();
    out.extend_from_slice(condition);
    out.push(')');
    out
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn chain(clean: &[char], start: usize, limit: usize) -> Option<(Text, Text, Text, usize)> {
    let hit = re(r"if\s*\(").match_at(clean, start)?;
    let after = close(clean, hit[1].unwrap() - 1, '(', ')')?;
    let cond = clean[hit[1].unwrap()..after - 1].to_vec();
    let first = arm(clean, skip(clean, after), limit)?;
    let other = re(r"else(?![\w])").match_at(clean, skip(clean, first.1))?;
    let inner = skip(clean, other[1].unwrap());
    let inner_hit = re(r"if\s*\(").match_at(clean, inner)?;
    let inner_after = close(clean, inner_hit[1].unwrap() - 1, '(', ')')?;
    let second = arm(clean, skip(clean, inner_after), limit)?;
    let other = re(r"else(?![\w])").match_at(clean, skip(clean, second.1))?;
    let third = arm(clean, skip(clean, other[1].unwrap()), limit)?;
    if squash(&second.0) != squash(&third.0) {
        return None;
    }
    Some((cond, first.0, second.0, third.1))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:goto|switch|for|while|do|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let Some(body_end) = (part.opening..part.end.min(clean.len())).rev().find(|&i| clean[i] == '}') else { return vec![] };
    let mut out: Vec<(String, Text)> = vec![];
    for spans in blocks(clean, part.opening + 1, body_end) {
        for (first, _) in spans {
            let Some((cond, x, y, end)) = chain(clean, first, body_end) else { continue };
            let line = clean[..first].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let lead: Text = if strip(&clean[line..first]).is_empty() { clean[line..first].to_vec() } else { vec![] };
            let build = |c: &[char], a: &[char], b: &[char]| -> Text {
                let mut t: Text = "if (".chars().collect();
                t.extend_from_slice(c);
                t.extend_from_slice(&[')', '\n']);
                t.extend_from_slice(&lead);
                t.push('{');
                t.extend_from_slice(a);
                t.extend_from_slice(&['}', '\n']);
                t.extend_from_slice(&lead);
                t.extend("else\n".chars());
                t.extend_from_slice(&lead);
                t.push('{');
                t.extend_from_slice(b);
                t.push('}');
                t
            };
            let plain = build(&cond, &x, &y);
            let swapped = build(&negate(&cond), &y, &x);
            for (fam, rep) in [(COLLAPSE_FAMILY, plain), (FAMILY, swapped)] {
                let item = (fam.to_string(), edit(source, &[(first, end, rep)]));
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chained_identical_arm_flip.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
