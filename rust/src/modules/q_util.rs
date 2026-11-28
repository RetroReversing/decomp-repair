//! Small helpers the wave-3 Q modules share: Python `re` conveniences over `crate::pyre`.
use crate::pyre::Regex;

pub type Text = Vec<char>;
pub type Caps = Vec<Option<usize>>;

/// `pattern.finditer(text, pos, endpos)`: the text is cut at `endpos` (as Python does), matching starts at `pos`.
pub fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Caps> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while let Some(c) = re.search_from(t, at, adv) {
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

/// Group `n` of a match (`None` when it did not take part).
pub fn grp<'a>(t: &'a [char], c: &Caps, n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

/// Index of a named group.
pub fn gi(re: &Regex, name: &str) -> usize {
    re.names[name]
}

/// `text[a:b]` for non-negative `a`, `b` (clamped).
pub fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(t.len());
    let a = a.min(b);
    &t[a..b]
}

/// `re.sub(pattern, '', text)`.
pub fn delete_all(re: &Regex, t: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re.find_all(t) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        out.extend_from_slice(&t[at..a]);
        at = b;
    }
    out.extend_from_slice(&t[at..]);
    out
}

/// `text.find(needle)` as an index, `None` for -1.
pub fn find_sub(t: &[char], needle: &[char], from: usize) -> Option<usize> {
    if from > t.len() { return None; }
    if needle.is_empty() { return Some(from); }
    (from..t.len()).find(|&i| t[i..].starts_with(needle))
}

pub fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// Replace `[a, b)` of `t` with `new`.
pub fn splice(t: &[char], a: usize, b: usize, new: &[char]) -> Text {
    cat(&[&t[..a], new, &t[b..]])
}

/// `t[a:b].strip()` with Python's whitespace.
pub fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !crate::scan::py_isspace(c)).map_or(a, |p| p + 1);
    &t[a..b]
}

/// `t[:a] + new + t[b:]` with Python's clamping of slices.
pub fn splice_py(t: &[char], a: usize, b: usize, new: &[char]) -> Text {
    let head = &t[..a.min(t.len())];
    let tail: &[char] = if b >= t.len() { &[] } else { &t[b..] };
    cat(&[head, new, tail])
}
