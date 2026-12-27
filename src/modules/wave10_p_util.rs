//! Small helpers the wave 10-P modules share: patterns written with `@ID@`/`@NUM@` placeholders, `re.fullmatch` as a
//! compiled regex, and captures read by group name.
use super::integer_repair_support::{IDENT, NUMBER};
use super::{cs, rx};
use crate::pyre::Regex;

pub type Text = Vec<char>;

/// The pattern with `@ID@` and `@NUM@` replaced by `integer_repair_support`'s `IDENT` and `NUMBER`.
pub fn pat(p: &str) -> String {
    p.replace("@ID@", IDENT).replace("@NUM@", NUMBER)
}

/// A regex with the placeholders filled and the given flags.
#[track_caller]
pub fn rxf(p: &str, flags: u32) -> Regex {
    rx(&[&cs(&pat(p))], flags)
}

/// `re.fullmatch(pattern, text, flags)` as a regex to call `match_at(text, 0)` on.
#[track_caller]
pub fn fm(p: &str, flags: u32) -> Regex {
    rx(&[&cs("(?:"), &cs(&pat(p)), &cs(r")\Z")], flags)
}

/// The text of a named group that took part in the match.
pub fn gn(t: &[char], c: &[Option<usize>], r: &Regex, n: &str) -> Text {
    let k = r.names[n];
    t[c[2 * k].unwrap()..c[2 * k + 1].unwrap()].to_vec()
}

/// The text of a named group, `None` when it did not take part.
pub fn gno(t: &[char], c: &[Option<usize>], r: &Regex, n: &str) -> Option<Text> {
    let k = r.names[n];
    Some(t[c[2 * k]?..c[2 * k + 1]?].to_vec())
}

/// The span of a named group.
pub fn gspan(c: &[Option<usize>], r: &Regex, n: &str) -> Option<(usize, usize)> {
    let k = r.names[n];
    Some((c[2 * k]?, c[2 * k + 1]?))
}

pub fn tx(x: &str) -> Text {
    cs(x)
}

pub fn st(x: &[char]) -> String {
    x.iter().collect()
}

/// `text.rfind('\n', 0, before) + 1`, the start of the line holding offset `before`.
pub fn line_start(text: &[char], before: usize) -> usize {
    text[..before.min(text.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

/// The leading spaces and tabs of the line starting at `line`.
pub fn indent_at(text: &[char], line: usize) -> Text {
    text[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}
