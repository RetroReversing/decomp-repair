//! condition_bit_inline.py: m2c's saved floating-point condition (`var_condition_bit`) written as the comparison where
//! it is tested.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{find_text, finditer, group, re, re_m, span, splice};
use super::escape;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "condition_bit_inline";
const LIMIT: usize = 4;
const KEYWORDS: [&str; 21] = [
    "if", "else", "sizeof", "u8", "s8", "u16", "s16", "u32", "s32", "f32", "f64", "int", "char", "short", "unsigned", "signed", "float",
    "double", "long", "void", "NULL",
];

/// `_squash`: runs of whitespace collapsed to one space, then stripped.
fn squash(text: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut in_space = false;
    for &c in text {
        if py_isspace(c) {
            in_space = true;
        } else {
            if in_space && !out.is_empty() {
                out.push(' ');
            }
            in_space = false;
            out.push(c);
        }
    }
    out
}

/// `_plain`.
fn plain(expr: &[char]) -> bool {
    !re(&format!(r"{IDENT}\s*\(|\+\+|--|[^=!<>]=(?!=)|(?<![&])&(?!&)|\?|,|\[|\bvolatile\b")).search(expr, 0).is_some()
}

/// `_written`.
fn written(name: &[char], text: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    re(&format!(r"(?<![\w.>])(?:\*\s*)?{n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(text, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{n}\b|\b{n}\s*(?:\+\+|--)|(?&)\s*{n}\b")).search(text, 0).is_some()
}

/// Python `text.replace(old, new)`.
fn replace(text: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    if old.is_empty() {
        for &c in text {
            out.extend_from_slice(new);
            out.push(c);
        }
        out.extend_from_slice(new);
        return out;
    }
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

fn children(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out = vec![];
    let (body_start, body_end) = (part.opening + 1, part.end.saturating_sub(1));
    let name_re = re(&format!(r"(?<![\w.>])({IDENT}\w*condition_bit\w*|condition_bit\w*)\b"));
    let vars: BTreeSet<Text> = finditer(&name_re, clean, body_start, body_end).iter().map(|m| group(clean, m, 1).to_vec()).collect();
    for var in vars {
        let v: String = escape(&var).iter().collect();
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let assigns = finditer(&re(&format!(r"(?<![\w.>]){v}\s*=(?!=)\s*(?P<expr>[^;{{}}]+?)\s*;")), clean, body_start, body_end);
        let tests = finditer(&re(&format!(r"\bif\s*\(\s*(?P<not>!\s*)?{v}\s*\)")), clean, body_start, body_end);
        let region = &clean[body_start.min(clean.len())..body_end.min(clean.len())];
        let declared = re_m(&format!(r"^[ \t]*(?:u8|s8|u16|s16|u32|s32|int|char|short|unsigned|signed)[ \t]+{v}[ \t]*;[ \t]*\n?")).find_all(region);
        if assigns.is_empty() || tests.is_empty() {
            continue;
        }
        let exprs: BTreeSet<Text> = assigns.iter().map(|a| squash(group(clean, a, 1))).collect();
        if exprs.len() != 1 {
            continue;
        }
        let expr = super::csource::strip(group(clean, &assigns[0], 1)).to_vec();
        if !plain(&expr) {
            continue;
        }
        let counted = assigns.len() + tests.len() + declared.len();
        if finditer(&mention, clean, body_start, body_end).len() != counted {
            continue;
        }
        let first = assigns[0][0].unwrap();
        let last = tests.iter().map(|t| t[1].unwrap()).max().unwrap();
        let ident = re(IDENT);
        let names: BTreeSet<Text> = ident
            .find_all(&expr)
            .iter()
            .map(|m| group(&expr, m, 0).to_vec())
            .filter(|n| {
                let s: String = n.iter().collect();
                !KEYWORDS.contains(&s.as_str())
            })
            .collect();
        let between = &clean[first..last.max(first)];
        let squashed = replace(&squash(between), &squash(&expr), &[' ']);
        if tests.iter().any(|t| t[0].unwrap() < first) || names.iter().any(|n| written(n, &squashed)) {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for assign in &assigns {
            let (start, end) = (assign[0].unwrap(), assign[1].unwrap());
            let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let tail = match source[end..].iter().position(|&c| c == '\n') {
                Some(p) => end + p + 1,
                None => source.len(),
            };
            if !super::csource::strip(&source[line..start]).is_empty() || !super::csource::strip(&source[end..tail]).is_empty() {
                edits.push((start, end, vec![';']));
            } else if re(r"(?<![?:])\b\w+\s*:\s*$").search(&source[..line], 0).is_some() {
                edits.push((start, end, vec![';']));
            } else {
                edits.push((line, tail, vec![]));
            }
        }
        for test in &tests {
            let negated = test[2].is_some();
            let mut t: Text = if negated { "if (!(".chars().collect() } else { "if (".chars().collect() };
            t.extend_from_slice(&expr);
            t.extend(if negated { "))" } else { ")" }.chars());
            edits.push((span(test, 0).0, span(test, 0).1, t));
        }
        for d in &declared {
            edits.push((body_start + d[0].unwrap(), body_start + d[1].unwrap(), vec![]));
        }
        edits.sort();
        edits.reverse();
        let child = splice(source.to_vec(), &edits);
        if child != source {
            let from = find_text(&child, name, 0);
            let tail: &[char] = match from {
                Some(p) => &child[p..],
                None => &child[child.len().saturating_sub(1)..],
            };
            if find_text(tail, &var, 0).is_none() {
                out.push((FAMILY.to_string(), child));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    children(source, name)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_bit_inline.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
