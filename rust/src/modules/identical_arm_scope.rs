//! identical_arm_scope.py: an `if (c) { S } else { S }` with equal arms written once, inside a one-shot `do { } while (0)`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, rstrip, lstrip, span};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "identical_arm_scope";
const LIMIT: usize = 8;

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let arms = re(r"(\bif\s*\(([^;{}]*)\)\s*)\{([^{}]*)\}\s*else\s*\{([^{}]*)\}");
    let cast = re(r"\(\s*(?:u|s)(?:8|16|32)\s*\)\s*");
    let effects = re(r"[A-Za-z_]\w*\s*\(|(?<![=!<>])=(?!=)|\+\+|--");
    let mut out: Vec<(String, Text)> = vec![];
    for m in finditer(&arms, &part.clean, part.opening, part.end) {
        let cond = super::csource::sub(&cast, group(&part.clean, &m, 2), &[]);
        if effects.search(&cond, 0).is_some() {
            continue;
        }
        let (a, b) = (squeeze(group(&part.clean, &m, 3)), squeeze(group(&part.clean, &m, 4)));
        if a.is_empty() || a != b {
            continue;
        }
        let (bs, be) = span(&m, 3);
        let lines: Vec<Text> = lstrip(rstrip(&source[bs..be]))
            .split(|&c| c == '\n')
            .map(|l| lstrip(rstrip(l)).to_vec())
            .filter(|l| !l.is_empty())
            .collect();
        let mut rep: Text = "do { ".chars().collect();
        rep.extend(lines.join(&' '));
        rep.extend(" } while (0);".chars());
        let (s0, e0) = span(&m, 0);
        let text = edit(source, &[(s0, e0, rep)]);
        if text != source {
            out.push((FAMILY.to_string(), text));
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "identical_arm_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
