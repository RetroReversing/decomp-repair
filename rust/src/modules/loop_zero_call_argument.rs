//! loop_zero_call_argument.py: replace matching non-negative integer literals in two identical 7..=12-arg calls
//! inside a `for (i = 0; ...; i++)` loop (unescaped, unmodified integer local `i`, no incoming goto/switch cases)
//! with `lit | (i & ~i)`.
//! Returns `None` (`"ni"`) when `view(source, name)` is `Some` and `header` is `None` (`"none"`, Python `TypeError`).
use super::call_site_prototype_repairs::split_args;
use super::cs;
use super::csource::{decimal_value, strip};
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::pattern_repairs::{close, close_paren, group, re, re_m, rstrip, slice, Edit};
use crate::pyre::Regex;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "loop_zero_call_argument";
const LIMIT: usize = 24;
const LOCAL_TYPES: [&str; 5] = ["s32", "u32", "int", "signed int", "unsigned int"];
const KEYWORDS: [&str; 6] = ["if", "while", "for", "switch", "sizeof", "return"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    super::escape(t).iter().collect()
}

fn line_counter_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b__(?:LINE|COUNTER)__\b"))
}
fn define_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re_m(r"^\s*#\s*define\b(?:[^\n\\]|\\\n)*"))
}
fn loop_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\bfor\s*\(\s*({IDENT})\s*=\s*0\s*;[^;{{}}]*;\s*\1\s*\+\+\s*\)\s*\{{")))
}
fn label_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?:^|[;{{}}])\s*({IDENT})\s*:(?!:)")))
}
fn switch_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bswitch\s*\("))
}
fn brace_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*\{"))
}
fn case_default_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(?:case|default)\b"))
}
fn call_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"\b({IDENT})\s*\(")))
}
fn semi_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;"))
}
fn lit_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:0[xX][0-9a-fA-F]+|\d+)\Z"))
}

fn parse_u32_max_i32(lit: &[char]) -> Option<u64> {
    if lit_re().match_at(lit, 0).is_none() {
        return None;
    }
    let val = if lit.len() >= 2 && lit[0] == '0' && (lit[1] == 'x' || lit[1] == 'X') {
        u64::from_str_radix(&st(&lit[2..]), 16).ok()?
    } else {
        let mut v: u64 = 0;
        for &c in lit {
            v = v.checked_mul(10)?.checked_add(decimal_value(c) as u64)?;
            if v > 0x7fff_ffff {
                return None;
            }
        }
        v
    };
    (val <= 0x7fff_ffff).then_some(val)
}

pub fn variants(source: &[char], name: &[char], header: Option<&[char]>) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let header = header?;
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    if line_counter_re().search(&context, 0).is_some() {
        return Some(vec![]);
    }
    let macros: Vec<&[char]> = define_re()
        .find_all(&context)
        .into_iter()
        .map(|m| &context[m[0].unwrap()..m[1].unwrap()])
        .collect();
    let locals: Vec<Text> = locals_for(&part)
        .into_iter()
        .filter(|d| LOCAL_TYPES.contains(&st(d.type_(&part)).as_str()))
        .map(|d| d.name(&part).to_vec())
        .collect();

    let mut result = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    for lp in loop_re().find_all(region) {
        let index = group(region, &lp, 1).to_vec();
        if !locals.contains(&index) {
            continue;
        }
        let esc_i = esc(&index);
        let idx_word = re(&format!(r"\b{esc_i}\b"));
        if macros.iter().any(|m| idx_word.search(m, 0).is_some()) {
            continue;
        }
        let opening = part.opening + lp[1].unwrap() - 1;
        let Some(end) = close(&part.clean, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let body = slice(&part.clean, opening + 1, end - 1);
        let mutated_re = re(&format!(
            r"\b{esc_i}\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*{esc_i}\b"
        ));
        if mutated_re.search(body, 0).is_some() {
            continue;
        }
        let labels: BTreeSet<Text> = label_re()
            .find_all(body)
            .into_iter()
            .map(|m| group(body, &m, 1).to_vec())
            .filter(|lbl| *lbl != cs("case") && *lbl != cs("default"))
            .collect();
        let mut outside = Vec::with_capacity((opening - part.opening) + part.end.saturating_sub(end));
        outside.extend_from_slice(slice(&part.clean, part.opening, opening));
        outside.extend_from_slice(slice(&part.clean, end, part.end));
        if labels
            .iter()
            .any(|lbl| re(&format!(r"\bgoto\s+{}\s*;", esc(lbl))).search(&outside, 0).is_some())
        {
            continue;
        }
        let mut switches: Vec<(usize, usize)> = vec![];
        for hit in switch_re().find_all(body) {
            let paren = opening + 1 + hit[1].unwrap() - 1;
            let Some(after) = close_paren(&part.clean, paren) else { continue };
            if after == 0 {
                continue;
            }
            let Some(brace) = brace_re().match_at(slice(&part.clean, after, end), 0) else { continue };
            let sw_open = after + brace[1].unwrap() - 1;
            let Some(stop) = close(&part.clean, sw_open, '{', '}') else { continue };
            if stop > 0 {
                switches.push((sw_open, stop));
            }
        }
        if case_default_re().find_all(body).into_iter().any(|h| {
            let pos = opening + 1 + h[0].unwrap();
            !switches.iter().any(|&(a, b)| a < pos && pos < b)
        }) {
            continue;
        }

        let mut calls: Vec<(Text, Vec<(usize, usize, Vec<Text>)>)> = vec![];
        for call in call_re().find_all(body) {
            let callee = group(body, &call, 1).to_vec();
            let callee_str = st(&callee);
            if KEYWORDS.contains(&callee_str.as_str()) {
                continue;
            }
            let callee_word = re(&format!(r"\b{}\b", esc(&callee)));
            if macros.iter().any(|m| callee_word.search(m, 0).is_some()) {
                continue;
            }
            let at = opening + 1 + call[0].unwrap();
            let prev = rstrip(slice(&part.clean, opening + 1, at));
            if !prev.last().is_some_and(|c| ";{}:".contains(*c)) {
                continue;
            }
            let paren = opening + 1 + call[1].unwrap() - 1;
            let Some(after) = close_paren(&part.clean, paren) else { continue };
            if after == 0 || semi_re().match_at(slice(&part.clean, after, end), 0).is_none() {
                continue;
            }
            let args = split_args(slice(source, paren + 1, after - 1));
            if let Some((_, sites)) = calls.iter_mut().find(|(c, _)| *c == callee) {
                sites.push((at, after, args));
            } else {
                calls.push((callee, vec![(at, after, args)]));
            }
        }

        let idx_str = st(&index);
        for (callee, sites) in calls {
            if sites.len() != 2 || sites[0].2.len() != sites[1].2.len() || !(7..=12).contains(&sites[0].2.len()) {
                continue;
            }
            let n_args = sites[0].2.len();
            let callee_str = st(&callee);
            for pos in 4..n_args {
                let literal = strip(&sites[0].2[pos]);
                if literal != strip(&sites[1].2[pos]) || parse_u32_max_i32(literal).is_none() {
                    continue;
                }
                let lit_str = st(literal);
                let mut edits: Vec<Edit> = Vec::with_capacity(2);
                for (start, stop, args) in &sites {
                    let mut changed: Vec<String> = args.iter().map(|a| st(a)).collect();
                    changed[pos] = format!("{lit_str} | ({idx_str} & ~{idx_str})");
                    edits.push((*start, *stop, cs(&format!("{callee_str}({})", changed.join(", ")))));
                }
                result.push((FAMILY.to_string(), edit(source, &edits)));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_zero_call_argument.variants" => {
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" {
                None
            } else {
                Some(text(a[2]))
            };
            Some(match variants(&text(a[0]), &text(a[1]), header.as_deref()) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
