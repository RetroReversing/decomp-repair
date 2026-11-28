//! Python's `str` character classes and simple lowercase mapping, from tables generated out of CPython itself
//! (tools/gen_unicode_tables.py), so `\d \w \s`, `isspace`, `isalnum` and IGNORECASE agree on every code point.
use crate::unicode_tables::{ALNUM, DECIMAL, LOWER, SPACE};

fn in_ranges(table: &[(u32, u32)], c: char) -> bool {
    let c = c as u32;
    if c < 0x80 {
        // the common case: a short linear probe of the first ranges is not worth it; binary search is fast enough
    }
    table.binary_search_by(|&(lo, hi)| if c < lo { std::cmp::Ordering::Greater } else if c > hi { std::cmp::Ordering::Less } else { std::cmp::Ordering::Equal }).is_ok()
}

/// `str.isspace()` for one character (also what `re`'s `\s` matches).
pub fn isspace(c: char) -> bool {
    match c {
        ' ' | '\t' | '\n' | '\r' | '\x0b' | '\x0c' => true,
        c if (c as u32) < 0x80 => ('\x1c'..='\x1f').contains(&c),
        _ => in_ranges(&SPACE, c),
    }
}
/// `str.isalnum()`.
pub fn isalnum(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_alphanumeric() } else { in_ranges(&ALNUM, c) }
}
/// `str.isdecimal()` (what `re`'s `\d` matches).
pub fn isdecimal(c: char) -> bool {
    if c.is_ascii() { c.is_ascii_digit() } else { in_ranges(&DECIMAL, c) }
}
/// `re`'s `\w`.
pub fn isword(c: char) -> bool { c == '_' || isalnum(c) }
/// The simple lowercase mapping (`c.lower()` when it is one character, else `c`).
pub fn lower(c: char) -> char {
    if c.is_ascii() { return c.to_ascii_lowercase(); }
    match LOWER.binary_search_by_key(&(c as u32), |&(k, _)| k) {
        Ok(i) => char::from_u32(LOWER[i].1).unwrap(),
        Err(_) => c,
    }
}
