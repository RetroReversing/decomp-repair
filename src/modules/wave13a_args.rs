//! Argument decoding shared by the wave 13-A ports: a wire string that Python would read as a `str`, and a flag list.
//! `None` means "hand back to Python" (`ni`): `None`/non-string arguments, which make the Python raise or behave differently.
use super::fmt::{items, text};

type Text = Vec<char>;

/// Whether the call comes through the in-process FFI (strings are `u:`-prefixed) rather than the hex CLI.
pub fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

/// A `str` argument. `none` and (FFI) any non-`u:` spelling is not a string.
pub fn str_arg(a: &str, ffi: bool) -> Option<Text> {
    if a == "none" || a.starts_with('[') || (ffi && !a.starts_with("u:")) {
        return None;
    }
    Some(text(a))
}

/// An optional list of `str` (a keyword like `flags=None`): `Some(vec![])` for absent/`None`/empty,
/// `None` when it is a bare string or holds a non-string (Python iterates characters or raises).
pub fn str_list(a: Option<&str>, ffi: bool) -> Option<Vec<Text>> {
    let Some(a) = a else { return Some(vec![]) };
    if a == "none" || (ffi && a == "0") {
        return Some(vec![]);
    }
    if !a.starts_with('[') {
        return None;
    }
    let mut out = vec![];
    for item in items(a) {
        out.push(str_arg(item, ffi)?);
    }
    Some(out)
}
