//! Small helpers shared by the wave 6-M ports (listing rows in, `[(family, source), ...]` out).
use super::fmt::*;
use crate::scan::py_isspace;

pub type Text = Vec<char>;
pub type Rows = Vec<(Text, Text, Text)>;

pub fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `' '.join(line.split())`.
pub fn squeeze_ws(line: &[char]) -> Text {
    let mut out = vec![];
    for w in line.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `'\n'.join(lines)`.
pub fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend_from_slice(l);
    }
    out
}

/// The target and candidate columns of `rows` with whitespace squeezed, empty cells dropped, joined by newlines.
pub fn squeezed_columns(rows: &Rows) -> (Text, Text) {
    let l: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| squeeze_ws(&r.1)).collect();
    let r: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| squeeze_ws(&r.2)).collect();
    (join_lines(&l), join_lines(&r))
}

pub fn decode_rows(a: &str) -> Rows {
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

pub fn encode_variants(v: Option<Vec<(String, Text)>>) -> String {
    match v {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&chars(f)), s(t)])),
        None => "ni".into(),
    }
}

/// `text.replace(from, to)` (all occurrences; `from` non-empty).
pub fn replace_all(text: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if !from.is_empty() && text[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `text.find(needle, start, end)`: the first match lying wholly in `text[start:end]`.
pub fn find_in(text: &[char], needle: &[char], start: usize, end: usize) -> Option<usize> {
    let end = end.min(text.len());
    if needle.len() > end.saturating_sub(start) {
        return None;
    }
    (start..=end - needle.len()).find(|&i| text[i..].starts_with(needle))
}

/// Concatenate pieces.
pub fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
