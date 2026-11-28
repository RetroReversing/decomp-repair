//! Small helpers the wave 5-L module twins share (nothing here has a Python counterpart of its own).
use super::fmt::*;
use super::{cs, escape};

pub type Text = Vec<char>;

/// `re.escape(t)` as a pattern string.
pub fn esc(t: &[char]) -> String {
    escape(t).into_iter().collect()
}

/// The answer of a `variants` that returns `[(family, text), ...]`.
pub fn answer(v: Option<Vec<(String, Text)>>) -> String {
    match v {
        None => "ni".to_string(),
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
    }
}

/// `rows`: a list of `(marker, left, right)` string triples.
pub fn rows(a: &str) -> Vec<(Text, Text, Text)> {
    items(a)
        .iter()
        .map(|r| {
            let p = items(r);
            (text(p[0]), text(p[1]), text(p[2]))
        })
        .collect()
}

/// `text.rfind(ch, start, end)` as an `isize` (-1 when absent); `end` is clipped to the text.
pub fn rfind_in(t: &[char], ch: char, start: usize, end: usize) -> isize {
    let end = end.min(t.len());
    let mut k = end;
    while k > start {
        k -= 1;
        if t[k] == ch {
            return k as isize;
        }
    }
    -1
}

/// `text.find(ch, start)` as an `isize`.
pub fn find_from(t: &[char], ch: char, start: usize) -> isize {
    (start..t.len()).find(|&k| t[k] == ch).map_or(-1, |k| k as isize)
}
