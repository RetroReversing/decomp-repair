//! Small helpers shared by the wave-21 batch A modules (narrow_expression_repairs ... captured_index_repairs): the
//! "hand back" error, `part.clean[:pos].rstrip()[-1:] in ';{}'`, `dict.fromkeys` on answers and the answer's wire form.
use super::fmt::{list, s, tuple};
use super::local_flow::TooDeep;
use super::pattern_repairs::{re, rstrip};
use super::{cs, escape};
use crate::pyre::Regex;

pub type Text = Vec<char>;

/// The Rust twin cannot answer (a flow nested deeper than `local_flow::MAX_DEPTH`, or the Python would raise): the dispatch answers `ni`.
#[derive(Debug)]
pub struct Bail;

impl From<TooDeep> for Bail {
    fn from(_: TooDeep) -> Bail {
        Bail
    }
}

pub fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `\bname\b` for an identifier `name`.
pub fn word_re(name: &[char]) -> Regex {
    re(&format!(r"\b{}\b", esc(name)))
}

/// `part.clean[:pos].rstrip()[-1:] in ';{}'`: the empty string counts as inside (`'' in ';{}'`).
pub fn boundary(clean: &[char], pos: usize) -> bool {
    matches!(rstrip(&clean[..pos.min(clean.len())]).last(), None | Some(';' | '{' | '}'))
}

/// `header + '\n' + source`.
pub fn joined(header: &[char], source: &[char]) -> Text {
    let mut t = header.to_vec();
    t.push('\n');
    t.extend_from_slice(source);
    t
}

/// `list(dict.fromkeys(items))`.
pub fn dedup<T: PartialEq>(items: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for i in items {
        if !out.contains(&i) {
            out.push(i);
        }
    }
    out
}

/// The wire form of `[(family, text), ...]`.
pub fn encode(r: &[(&str, Text)]) -> String {
    list(r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))
}

pub fn arch_of(x: &str) -> Option<Text> {
    if x == "none" { None } else { Some(super::fmt::text(x)) }
}

/// `' '.join(text.split())`.
pub fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}
