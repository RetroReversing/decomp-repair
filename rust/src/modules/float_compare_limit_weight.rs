//! float_compare_limit_weight.py: hoist the first `f`-suffixed float literal operand in each non-`else if`
//! comparison into a fresh `float limit;` assigned inside `do { ... } while (0);` scopes of depths 2, 1, 3 when `asm`
//! has a single-precision compare (`c.*.s`). `variants` is infallible; `dispatch` guards nullable `asm`.
use super::cs;
use super::csource::{blank, find, rfind_char};
use super::pattern_repairs::{close, close_paren, re, slice};
use super::wave3_m_util::find_ch;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "float_compare_limit_weight";
const LIMIT: usize = 9;
const DEPTHS: [usize; 3] = [2, 1, 3];
const LITERAL: &str = r"(?:\d+\.\d*|\.\d+|\d+(?=[eE]))(?:[eE][+-]?\d+)?[fF]";
const RELATION: &str = r"(?:<=|>=|==|!=|(?<![-<>])<(?![<=])|(?<![-<>])>(?![>=]))";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn compares_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bc\.(?:lt|le|eq|olt|ole|ult|ule|ueq)\.s\b"))
}
fn right_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"{RELATION}\s*({LITERAL})(?=\s*(?:\)|&&|\|\|))")))
}
fn left_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:(?<=\()|(?<=&&)|(?<=\|\|))\s*({LITERAL})\s*{RELATION}")))
}
fn if_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?<=[;{}])(\s*)if\s*\("))
}

fn fresh(clean: &[char]) -> String {
    let mut name = "limit".to_string();
    let mut n = 2usize;
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name = format!("limit{n}");
        n += 1;
    }
    name
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if asm.is_empty() || compares_re().search(asm, 0).is_none() {
        return vec![];
    }
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let local = fresh(&clean);
    let local_cs = cs(&local);
    let mut results = vec![];
    for m in if_re().find_all(slice(&clean, opening, end)) {
        let start = opening + m[0].unwrap() + (m[3].unwrap() - m[2].unwrap());
        let cond_open = opening + m[1].unwrap() - 1;
        let Some(cond_close) = close_paren(&clean, cond_open) else { continue };
        if cond_close == 0 {
            continue;
        }
        let condition = slice(&clean, cond_open, cond_close);
        let Some(hit) = right_re().search(condition, 0).or_else(|| left_re().search(condition, 0)) else {
            continue;
        };
        let a = cond_open + hit[2].unwrap();
        let b = cond_open + hit[3].unwrap();
        let line = (rfind_char(source, '\n', start) + 1) as usize;
        let indent: Text = source[line..]
            .iter()
            .take_while(|&&c| c == ' ' || c == '\t')
            .copied()
            .collect();
        let lit = slice(source, a, b);
        for &depth in &DEPTHS {
            let mut setting = Text::new();
            for _ in 0..depth {
                setting.extend_from_slice(&cs("do { "));
            }
            setting.extend_from_slice(&local_cs);
            setting.extend_from_slice(&cs(" = "));
            setting.extend_from_slice(lit);
            setting.push(';');
            for _ in 0..depth {
                setting.extend_from_slice(&cs(" } while (0);"));
            }
            let mut spliced = Vec::with_capacity(source.len() + setting.len() + indent.len() + 32);
            spliced.extend_from_slice(&source[..start]);
            spliced.extend_from_slice(&setting);
            spliced.push('\n');
            spliced.extend_from_slice(&indent);
            spliced.extend_from_slice(&source[start..a]);
            spliced.extend_from_slice(&local_cs);
            spliced.extend_from_slice(&source[b..]);

            let decl = cs(&format!("\n    float {};", st(&local_cs)));
            let mut text = Vec::with_capacity(spliced.len() + decl.len());
            text.extend_from_slice(&spliced[..opening + 1]);
            text.extend_from_slice(&decl);
            text.extend_from_slice(&spliced[opening + 1..]);
            results.push((FAMILY.to_string(), text));
        }
    }
    results.truncate(LIMIT);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_compare_limit_weight.variants" => {
            let asm = if a.len() > 2 && a[2] != "none" { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &asm), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}
