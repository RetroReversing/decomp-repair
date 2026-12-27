//! Small helpers shared by the wave 24A ports (regex `fullmatch`, escaping, a flag for numbers too big for `i128`).
use super::pattern_repairs::{py_int, re};
use super::escape;
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::cell::Cell;

thread_local! {
    static OVERFLOW: Cell<bool> = const { Cell::new(false) };
}

/// `re.fullmatch(pattern, text)`.
pub fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `re.fullmatch` with a compiled-pattern string given as pieces (kept for symmetry with `rx`).
pub fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

pub fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// A compiled pattern from a format string.
#[track_caller]
pub fn rg(p: &str) -> Regex {
    re(p)
}

/// Forget an overflow noted earlier (call at the start of a function that checks `overflowed`).
pub fn clear_overflow() {
    OVERFLOW.with(|c| c.set(false));
}

/// True when a number since `clear_overflow` did not fit in `i128` (Python's ints are unbounded: hand the case back).
pub fn overflowed() -> bool {
    OVERFLOW.with(|c| c.get())
}

pub fn note_overflow() {
    OVERFLOW.with(|c| c.set(true));
}

/// `int(text, base)` of a text that is a valid literal (whitespace around it is allowed, as Python does); an
/// unrepresentable value sets the overflow flag and answers 0.
pub fn int_of(text: &[char], base: u32) -> i128 {
    let mut a = 0;
    let mut b = text.len();
    while a < b && py_isspace(text[a]) {
        a += 1;
    }
    while b > a && py_isspace(text[b - 1]) {
        b -= 1;
    }
    match py_int(&text[a..b], base) {
        Some(v) => v,
        None => {
            note_overflow();
            0
        }
    }
}

pub fn add(a: i128, b: i128) -> i128 {
    a.checked_add(b).unwrap_or_else(|| {
        note_overflow();
        0
    })
}

pub fn mul(a: i128, b: i128) -> i128 {
    a.checked_mul(b).unwrap_or_else(|| {
        note_overflow();
        0
    })
}

/// The modules' `_number(text)`: a C literal with an optional leading `-` (`-0xA0`), hex when it starts with `0x` after the sign.
/// A text Python's `int` rejects, or a value beyond `i128`, sets the overflow flag (hand the case back) and gives 0.
pub fn number(text: &[char]) -> i128 {
    let (sign, digits): (i128, &[char]) = if text.first() == Some(&'-') {
        let mut a = 1;
        while a < text.len() && py_isspace(text[a]) {
            a += 1;
        }
        (-1, &text[a..])
    } else {
        (1, text)
    };
    let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
    match py_int(digits, if hex { 16 } else { 10 }) {
        Some(v) => mul(sign, v),
        None => {
            note_overflow();
            0
        }
    }
}
