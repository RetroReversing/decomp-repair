//! switch_weight_ladder.py: wrap switches in nested `do { ... } while (0);` scopes (depths 2..=8) to vary GCC
//! loop-depth allocation weights. `variants(source, name)` is infallible on valid `&[char]` slices.
use super::cs;
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "switch_weight_ladder";
const LIMIT: usize = 64;

fn switch_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bswitch\s*\("))
}
fn disqualifier_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"\b(?:goto|asm|__asm__|setjmp|longjmp)\b|^\s*#"))
}
fn brace_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}
fn continue_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bcontinue\b"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let body = slice(&clean, span.0, span.1);
    if disqualifier_re().search(body, 0).is_some() {
        return vec![];
    }
    let mut out = vec![];
    for found in finditer(switch_re(), &clean, span.0, span.1) {
        let Some(cond_end) = close_paren(&clean, found[1].unwrap() - 1) else { continue };
        if cond_end == 0 {
            continue;
        }
        let Some(brace) = brace_re().match_at(slice(&clean, cond_end, span.1), 0) else { continue };
        let opening = cond_end + brace[1].unwrap() - 1;
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        if end == 0 || end > span.1 || continue_re().search(&clean[opening..end], 0).is_some() {
            continue;
        }
        let fstart = found[0].unwrap();
        let sw = &source[fstart..end];
        for depth in 2..=8usize {
            let mut text = Vec::with_capacity(source.len() + depth * 19);
            text.extend_from_slice(&source[..fstart]);
            for _ in 0..depth {
                text.extend_from_slice(&cs("do { "));
            }
            text.extend_from_slice(sw);
            for _ in 0..depth {
                text.extend_from_slice(&cs(" } while (0);"));
            }
            text.extend_from_slice(&source[end..]);
            out.push((FAMILY.to_string(), text));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_weight_ladder.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}
