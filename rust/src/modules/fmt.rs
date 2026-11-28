//! The wire format of `moddiff` (rust/src/bin/moddiff.rs) and tests/module_diff.py, one canonical spelling per value.
//! Arguments in: text and strings are code points in hex joined by `.` (`-` empty); ints decimal; bools `0`/`1`;
//! a list is its items joined by `,` inside `[ ]` after each item is encoded (nested lists nest); `none` is `none`.
//! Answers out: `ni` (the Python reads the arguments in its own way: keep the Python), `none`, `i:N`, `b:0|1`,
//! `s:<hex>`, `[a,b,...]`, `(a,b,...)` -- items use the same spellings, ints inside a list or tuple as bare numbers.

pub fn text(a: &str) -> Vec<char> {
    if a == "-" { return vec![]; }
    a.split('.').map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap()).collect()
}
pub fn int(a: &str) -> isize { a.parse().unwrap() }
pub fn boolean(a: &str) -> bool { a == "1" }

/// Decode `[x,y,z]` into its top-level items (not decoded further).
pub fn items(a: &str) -> Vec<&str> {
    let inner = a.strip_prefix('[').and_then(|x| x.strip_suffix(']')).unwrap();
    if inner.is_empty() { return vec![]; }
    let (mut depth, mut start, mut out) = (0, 0, vec![]);
    for (i, c) in inner.char_indices() {
        match c { '[' | '(' => depth += 1, ']' | ')' => depth -= 1, ',' if depth == 0 => { out.push(&inner[start..i]); start = i + 1; } _ => {} }
    }
    out.push(&inner[start..]);
    out
}

pub fn s(v: &[char]) -> String {
    if v.is_empty() { return "s:-".into(); }
    format!("s:{}", v.iter().map(|c| format!("{:x}", *c as u32)).collect::<Vec<_>>().join("."))
}
pub fn b(v: bool) -> String { format!("b:{}", v as u8) }
pub fn i<T: std::fmt::Display>(v: T) -> String { format!("i:{v}") }
pub fn opt<T>(v: Option<T>, f: impl Fn(T) -> String) -> String { v.map_or("none".into(), f) }
pub fn list<T>(v: &[T], f: impl Fn(&T) -> String) -> String {
    format!("[{}]", v.iter().map(f).collect::<Vec<_>>().join(","))
}
pub fn tuple(parts: &[String]) -> String { format!("({})", parts.join(",")) }
