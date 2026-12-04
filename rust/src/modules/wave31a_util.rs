//! Small helpers shared by the wave 31A ports: macro lookup, flag parsing for dispatch, substring counting.
use super::pointer_pair_repairs::Macros;

pub type Text = Vec<char>;

/// `macros[key]` as `(params, body)`.
pub fn mget<'a>(macros: &'a Macros, k: &[char]) -> Option<&'a (Text, Option<Text>, Text)> {
    macros.iter().find(|e| e.0 == k)
}

/// `str.count(needle)` for a non-empty needle (non-overlapping).
pub fn count_sub(t: &[char], needle: &[char]) -> usize {
    let (mut n, mut i) = (0, 0);
    while i + needle.len() <= t.len() {
        if &t[i..i + needle.len()] == needle {
            n += 1;
            i += needle.len();
        } else {
            i += 1;
        }
    }
    n
}

/// `str.replace(old, new)` for a non-empty `old`.
pub fn replace_sub(t: &[char], old: &[char], new: &[char]) -> Text {
    let (mut out, mut i) = (vec![], 0);
    while i < t.len() {
        if i + old.len() <= t.len() && &t[i..i + old.len()] == old {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// The `flags` argument as the paired-coordinate modules read it: `none`, a list of strings, or one string split on
/// whitespace. `None` when the argument has another shape (hand back).
pub fn parse_flags(a: &str) -> Option<Vec<Text>> {
    use super::fmt::{items, text};
    if a == "none" {
        return Some(vec![]);
    }
    if a.starts_with('[') {
        let raw = items(a);
        if raw.iter().any(|i| *i == "none" || i.starts_with('[')) {
            return None;
        }
        return Some(raw.iter().map(|i| text(i)).collect());
    }
    let t = text(a);
    Some(t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| w.to_vec()).collect())
}
