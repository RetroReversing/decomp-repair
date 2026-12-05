//! permuter_formatting.py: ported `_layout_c` only (comments and directives blanked, offsets kept; `ni` where the Python
//! raises on a backslash-continued source). `LineGroups` parses with a caller-supplied pycparser `parse_unit` and walks its
//! AST nodes (`Compound`, `Assignment`, `coord`): a Python object graph with no wire form, so it stays in the Python (`ni`).
use super::csource::sub_with;
use super::{cs, rx};
use crate::pyre::{DOTALL, MULTILINE};

fn blank(t: &[char]) -> Vec<char> {
    t.iter().map(|&c| if c == '\r' || c == '\n' { c } else { ' ' }).collect()
}

/// `_layout_c(source)`; `None` where the Python raises `ValueError`.
pub fn layout_c(source: &[char]) -> Option<Vec<char>> {
    if source.windows(2).any(|w| w == ['\\', '\n']) || source.windows(3).any(|w| w == ['\\', '\r', '\n']) {
        return None;
    }
    let comments = rx(&[&cs(r#"//[^\n]*|/\*.*?\*/|("(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*')"#)], DOTALL);
    let s = sub_with(&comments, source, |t, m| match (m[2], m[3]) {
        (Some(a), Some(b)) => t[a..b].to_vec(),
        _ => blank(&t[m[0].unwrap()..m[1].unwrap()]),
    });
    let directive = rx(&[&cs(r"^[ \t]*#[^\n]*")], MULTILINE);
    Some(sub_with(&directive, &s, |t, m| blank(&t[m[0].unwrap()..m[1].unwrap()])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter_formatting._layout_c" => Some(match layout_c(&text(a[0])) {
            Some(v) => s(&v),
            None => "ni".into(),
        }),
        n if n.starts_with("permuter_formatting.") => Some("ni".into()),
        _ => None,
    }
}
