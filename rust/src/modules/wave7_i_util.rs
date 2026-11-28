//! Small helpers shared by the wave 7-I ports (measured_* row readers and friends).
use crate::scan::py_isspace;

/// A code-point slice as a `String` (for building patterns and replacements).
pub fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `' '.join(text.split())`.
pub fn squash(t: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut in_word = false;
    for &c in t {
        if py_isspace(c) {
            in_word = false;
        } else {
            if !in_word && !out.is_empty() {
                out.push(' ');
            }
            in_word = true;
            out.push(c);
        }
    }
    out
}

/// `'\n'.join(' '.join(row.split()) for row in rows if row)`: the measured rows of one side as one text.
pub fn side_text<'a>(rows: impl Iterator<Item = &'a [char]>) -> Vec<char> {
    let mut out: Vec<char> = vec![];
    let mut first = true;
    for r in rows.filter(|r| !r.is_empty()) {
        if !first {
            out.push('\n');
        }
        first = false;
        out.extend(squash(r));
    }
    out
}

/// Whether `needle` occurs in `t` (`needle in t`).
pub fn has(t: &[char], needle: &str) -> bool {
    super::pattern_repairs::contains(t, needle)
}

/// The `(marker, left, right)` rows of the wire format.
pub type Rows = Vec<(Vec<char>, Vec<char>, Vec<char>)>;

/// Decode the `rows` argument (a list of 3-tuples of strings).
pub fn decode_rows(a: &str) -> Rows {
    use super::fmt::*;
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

/// The `[(family, text), ...]` answer.
pub fn answer(v: Option<Vec<(String, Vec<char>)>>) -> String {
    use super::fmt::*;
    match v {
        None => "ni".to_string(),
        Some(v) => list(&v, |(f, t)| tuple(&[s(&super::cs(f)), s(t)])),
    }
}
