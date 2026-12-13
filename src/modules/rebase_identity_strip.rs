//! rebase_identity_strip.py: a pointer rebased onto its own symbol through two identity helpers, written as the pointer.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close_paren, finditer, rstrip, lstrip, re, slice, span, Edit};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const FAMILY: &str = "rebase_identity_strip";
const BYTE: &str = r"(?:u8|s8|char|unsigned\s+char|signed\s+char)";

type Text = Vec<char>;

fn full(p: &str) -> Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `dict[name] = value` keeping the first insertion position.
fn put(d: &mut Vec<(Text, Text)>, k: Text, v: Text) {
    match d.iter_mut().find(|(n, _)| *n == k) {
        Some(e) => e.1 = v,
        None => d.push((k, v)),
    }
}

/// `_helpers(text)`: `({base helper: symbol}, {rebase helper: symbol})` in insertion order.
pub fn helpers(text: &[char]) -> (Vec<(Text, Text)>, Vec<(Text, Text)>) {
    let definition = re(&format!(
        r"\b(?:static|inline)\s+(?:static\s+|inline\s+)*[\w\s*]*?\b(?P<name>{IDENT})\s*\((?P<params>[^()]*)\)\s*\{{\s*return\s+(?P<body>[^;{{}}]*);\s*\}}"
    ));
    let base = full(&format!(r"\(*(?:\(\s*[\w\s*]+\)\s*)?(?&)\s*(?P<symbol>{IDENT})\s*\)*"));
    let rebase = full(&format!(
        r"\(*\(\s*{BYTE}\s*\*\s*\)\s*\(*\s*&\s*(?P<symbol>{IDENT})\s*\)*\s*\)*\s*\+\s*\(\s*(?P<a>{IDENT})\s*-\s*\(*\s*\(\s*{BYTE}\s*\*\s*\)\s*(?P<b>{IDENT})\s*\)*\s*\)"
    ));
    let (mut bases, mut rebases) = (vec![], vec![]);
    let clean = blank(text);
    for m in finditer(&definition, &clean, 0, clean.len()) {
        let nm = &clean[span(&m, definition.names["name"]).0..span(&m, definition.names["name"]).1];
        let params_t = &clean[span(&m, definition.names["params"]).0..span(&m, definition.names["params"]).1];
        let params: Vec<&[char]> =
            params_t.split(|&c| c == ',').map(strip).filter(|p| !p.is_empty() && *p != cs("void")).collect();
        let body = strip(&clean[span(&m, definition.names["body"]).0..span(&m, definition.names["body"]).1]);
        if params.is_empty() {
            if let Some(h) = base.match_at(body, 0) {
                let (a, b) = span(&h, base.names["symbol"]);
                put(&mut bases, nm.to_vec(), body[a..b].to_vec());
            }
        } else if params.len() == 2 {
            let names: Vec<&[char]> = params
                .iter()
                .map(|p| {
                    let cut = p.iter().rposition(|&c| py_isspace(c) || c == '*').map_or(0, |i| i + 1);
                    &p[cut..]
                })
                .collect();
            if let Some(h) = rebase.match_at(body, 0) {
                let g = |n: &str| {
                    let (a, b) = span(&h, rebase.names[n]);
                    &body[a..b]
                };
                if g("a") == names[0] && g("b") == names[1] {
                    put(&mut rebases, nm.to_vec(), g("symbol").to_vec());
                }
            }
        }
    }
    (bases, rebases)
}

/// `_split(text)`: top-level comma-separated pieces (the Python loop: only parentheses nest).
fn split(text: &[char]) -> Vec<Text> {
    let (mut parts, mut depth, mut start) = (vec![], 0i64, 0usize);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == ',' && depth == 0 {
            parts.push(text[start..i].to_vec());
            start = i + 1;
        }
    }
    parts.push(text[start..].to_vec());
    parts
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let (bases, rebases) = helpers(&all);
    if rebases.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let alts: Vec<String> = rebases.iter().map(|(n, _)| escape(n).iter().collect()).collect();
    let rx = re(&format!(r"\b(?P<fn>{})\s*\(", alts.join("|")));
    let region = slice(&clean, sp.0, sp.1);
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&rx, region, 0, region.len()) {
        let open_at = sp.0 + m[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, open_at) else { continue };
        let parts = split(slice(source, open_at + 1, end - 1));
        if parts.len() != 2 {
            continue;
        }
        let fname = &region[span(&m, rx.names["fn"]).0..span(&m, rx.names["fn"]).1];
        let symbol = &rebases.iter().find(|(n, _)| n == fname).unwrap().1;
        let second: Text = parts[1].iter().copied().filter(|&c| !py_isspace(c)).collect();
        let call = full(&format!(r"({IDENT})\(\)")).match_at(&second, 0);
        let by_call = match call {
            Some(c) => {
                let nm = &second[span(&c, 1).0..span(&c, 1).1];
                bases.iter().find(|(n, _)| n == nm).map(|(_, s)| s == symbol).unwrap_or(false)
            }
            None => false,
        };
        let sym: String = escape(symbol).iter().collect();
        if !(by_call || full(&format!(r"\(*(?:\(\w+\*\))?(?&){sym}\)*")).match_at(&second, 0).is_some()) {
            continue;
        }
        let mut text = vec!['('];
        text.extend_from_slice(strip(&parts[0]));
        text.push(')');
        edits.push((sp.0 + m[0].unwrap(), end, text));
    }
    edits.sort();
    let mut kept: Vec<Edit> = vec![];
    for e in edits {
        if kept.last().map_or(true, |k| e.0 >= k.1) {
            kept.push(e);
        }
    }
    if kept.is_empty() { vec![] } else { vec![(cs(FAMILY), edit(source, &kept))] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rebase_identity_strip.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
