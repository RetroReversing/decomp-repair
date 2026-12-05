//! c_scan.py: small scanners over comment-free C text (`csource::blank`'s output), shared by the loop-shape families.
//! Every function mirrors the pure-Python function of the same name (the Cython kernels give the same answers).
//! Outer `None` / `ni`: arguments for which Python raises (`IndexError`) or reads negative indexes from the end; the
//! caller keeps the Python for those. `crate::scan` holds the kernels these were checked against.
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use crate::unicode::isalnum;
use std::sync::OnceLock;

pub use super::csource::strip;

/// `LOOP_HEADER`: `(?:\b(?:for|while)\s*\(.*\)|\bdo)\s*$` (DOTALL).
pub fn loop_header() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"(?:\b(?:for|while)\s*\(.*\)|\bdo)\s*$")], DOTALL))
}

fn switch_header() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| rx(&[&cs(r"\bswitch\s*\(.*\)$")], DOTALL))
}

/// `_close(clean, opening, left, right)`: index of the bracket closing the one at `opening`, or -1.
/// `left`/`right` are Python strings (a string longer than one character never equals a character).
/// `None`: `opening < 0`.
pub fn close(clean: &[char], opening: isize, left: &[char], right: &[char]) -> Option<isize> {
    if opening < 0 { return None; }
    let (l, r) = (if left.len() == 1 { Some(left[0]) } else { None }, if right.len() == 1 { Some(right[0]) } else { None });
    let mut depth = 0i64;
    for i in opening as usize..clean.len() {
        let c = Some(clean[i]);
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
            if depth == 0 { return Some(i as isize); }
        }
    }
    Some(-1)
}

/// `_enclosing_block(clean, at, lo)`: index of the `{` of the innermost block around `at` (not before `lo`), or -1.
/// `None`: Python raises `IndexError` (`at - 1` past the text) or `lo < 0` wraps.
pub fn enclosing_block(clean: &[char], at: isize, lo: isize) -> Option<isize> {
    let n = clean.len() as isize;
    if lo < 0 || (at - 1 >= n && at - 1 >= lo) { return None; }
    let (mut depth, mut i) = (0, at - 1);
    while i >= lo {
        match clean[i as usize] {
            '}' => depth += 1,
            '{' => {
                if depth == 0 { return Some(i); }
                depth -= 1;
            }
            _ => {}
        }
        i -= 1;
    }
    Some(-1)
}

/// `_header_before(clean, opening)`: the statement header just before the `{` at `opening` (`if (...)`, `for (;;)`, `do`).
/// `None`: Python raises `IndexError` (`opening > len`).
pub fn header_before(clean: &[char], opening: isize) -> Option<Vec<char>> {
    if opening > clean.len() as isize { return None; }
    if opening <= 0 { return Some(vec![]); }
    let (mut depth, mut i) = (0i64, opening - 1);
    while i >= 0 {
        match clean[i as usize] {
            ')' => depth += 1,
            '(' => depth -= 1,
            ';' | '{' | '}' if depth == 0 => break,
            _ => {}
        }
        i -= 1;
    }
    Some(strip(&clean[(i + 1) as usize..opening as usize]).to_vec())
}

/// `_header_opens_loop(header, word)`.
pub fn header_opens_loop(header: &[char], word: &[char]) -> bool {
    loop_header().search(header, 0).is_some() || (word == cs("break").as_slice() && switch_header().search(header, 0).is_some())
}

/// `_own_loop_statements(clean, lo, hi, word)`: offsets in `clean[lo:hi]` of `word` (`continue`/`break`) that belong to
/// the loop whose body is that range, not to a loop nested inside it. `None`: Python raises or wraps (`lo < 0`,
/// `hi > len`) or `word` is empty.
pub fn own_loop_statements(clean: &[char], lo: isize, hi: isize, word: &[char]) -> Option<Vec<usize>> {
    if hi <= lo { return Some(vec![]); }
    let n = clean.len();
    if lo < 0 || hi as usize > n || word.is_empty() { return None; }
    let (mut stack, mut out): (Vec<bool>, Vec<usize>) = (vec![], vec![]);
    let (mut depth_paren, mut boundary) = (0i64, lo - 1);
    for i in lo as usize..hi as usize {
        let c = clean[i];
        if c == '(' {
            depth_paren += 1;
        } else if c == ')' {
            depth_paren -= 1;
        } else if c == '{' && depth_paren == 0 {
            let header = strip(&clean[(boundary + 1) as usize..i]);
            stack.push(header_opens_loop(header, word));
            boundary = i as isize;
        } else if c == '}' && depth_paren == 0 {
            stack.pop();
            boundary = i as isize;
        } else if c == ';' && depth_paren == 0 {
            boundary = i as isize;
        } else if clean[i..].starts_with(word)
            && !(i > 0 && (isalnum(clean[i - 1]) || clean[i - 1] == '_'))
            && !(i + word.len() < n && (isalnum(clean[i + word.len()]) || clean[i + word.len()] == '_'))
            && !stack.iter().any(|&b| b)
        {
            out.push(i);
        }
    }
    Some(out)
}

/// `normal(text)`: `text` with every run of whitespace one space (`' '.join(text.split())`).
pub fn normal(text: &[char]) -> Vec<char> {
    let mut out = vec![];
    let mut pending = false;
    for &c in text {
        if py_isspace(c) {
            pending = true;
        } else {
            if pending && !out.is_empty() { out.push(' '); }
            pending = false;
            out.push(c);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let ni = || "ni".to_string();
    Some(match name {
        "c_scan._close" | "c_scan.close" => match close(&text(a[0]), int(a[1]), &text(a[2]), &text(a[3])) { Some(v) => i(v), None => ni() },
        "c_scan._enclosing_block" | "c_scan.enclosing_block" => match enclosing_block(&text(a[0]), int(a[1]), int(a[2])) { Some(v) => i(v), None => ni() },
        "c_scan._header_before" | "c_scan.header_before" => match header_before(&text(a[0]), int(a[1])) { Some(v) => s(&v), None => ni() },
        "c_scan._header_opens_loop" => b(header_opens_loop(&text(a[0]), &text(a[1]))),
        "c_scan._own_loop_statements" | "c_scan.own_loop_statements" => match own_loop_statements(&text(a[0]), int(a[1]), int(a[2]), &text(a[3])) {
            Some(v) => list(&v, |x| x.to_string()),
            None => ni(),
        },
        "c_scan.normal" => s(&normal(&text(a[0]))),
        _ => return None,
    })
}
