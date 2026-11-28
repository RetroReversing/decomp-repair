//! loop_condition_literal_local.py: a literal a loop's condition compares with, set into a local just before the loop.
//! A literal Python's `int()` rejects (`09`: an octal with a digit 8 or 9) or one past an `i128` is handed back.
use super::integer_repair_support::{edit, view, NUMBER};
use super::pattern_repairs::{finditer, group, py_int, re, slice, span, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "loop_condition_literal_local";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `_closing(text, opening)`: the matching bracket of a `(` or `{`, -1 when it never closes.
fn closing(text: &[char], opening: usize) -> isize {
    let open = text[opening];
    let pair = if open == '(' { ')' } else { '}' };
    let mut depth = 0i64;
    for index in opening..text.len() {
        if text[index] == open {
            depth += 1;
        } else if text[index] == pair {
            depth -= 1;
            if depth == 0 {
                return index as isize;
            }
        }
    }
    -1
}

/// `_statement_start(text, at)`.
fn statement_start(text: &[char], at: usize) -> bool {
    let mut b = at;
    while b > 0 && py_isspace(text[b - 1]) {
        b -= 1;
    }
    b > 0 && "{};".contains(text[b - 1])
}

/// `_loops(text, start, end)`: `(begin, condition, end)` of each loop, unsorted.
fn loops(text: &[char], start: usize, end: usize) -> Vec<(usize, usize, isize)> {
    let mut found = vec![];
    let mut tails: Vec<usize> = vec![];
    let tail_re = re(r"\s*while\s*\(");
    for m in finditer(&re(r"\bdo\s*\{"), text, start, end) {
        let close = closing(text, m[1].unwrap() - 1);
        let tail = if close >= 0 { tail_re.match_at(text, close as usize + 1) } else { None };
        if let Some(tail) = tail {
            let w = (tail[0].unwrap()..text.len()).find(|&i| text[i..].starts_with(&s("while"))).unwrap();
            tails.push(w);
            found.push((m[0].unwrap(), tail[1].unwrap() - 1, closing(text, tail[1].unwrap() - 1)));
        }
    }
    for m in finditer(&re(r"\bwhile\s*\("), text, start, end) {
        if !tails.contains(&m[0].unwrap()) {
            found.push((m[0].unwrap(), m[1].unwrap() - 1, closing(text, m[1].unwrap() - 1)));
        }
    }
    found
}

/// `_value(text)`: `None` where Python's `int()` raises.
fn value(text: &[char]) -> Option<i128> {
    let mut t: Text = text.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    while matches!(t.last(), Some('u' | 'U' | 'l' | 'L')) {
        t.pop();
    }
    let negative = t.first() == Some(&'-');
    let digits: Text = t.iter().copied().skip_while(|&c| c == '-').collect();
    let base = if digits.len() >= 2 && digits[1].to_ascii_lowercase() == 'x' && digits[0] == '0' {
        16
    } else if digits.len() > 1 && digits[0] == '0' {
        8
    } else {
        10
    };
    let number = if base == 8 {
        let mut n: i128 = 0;
        for &c in &digits {
            let d = c.to_digit(8)?;
            n = n.checked_mul(8)?.checked_add(d as i128)?;
        }
        n
    } else {
        py_int(&digits, base)?
    };
    Some(if negative { -number } else { number })
}

fn types(value: i128) -> Vec<&'static str> {
    if (-0x8000..0).contains(&value) || (0 < value && value <= 0x7FFF) {
        vec!["s16", "s32"]
    } else if 0x7FFF < value && value <= 0xFFFF {
        vec!["u16", "s32"]
    } else if (-0x80000000..=0x7FFFFFFF).contains(&value) {
        vec!["s32"]
    } else {
        vec![]
    }
}

/// `variants(source, name, header='')`; `None` when a literal is one Python's `int()` rejects.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(part) = view(source, name) else { return Some(result) };
    let text = &part.clean;
    let mut index = 0;
    while re(&format!(r"\bloop_literal{index}\b")).search(source, 0).is_some() {
        index += 1;
    }
    let local = format!("loop_literal{index}");
    let mut both = source.to_vec();
    both.extend_from_slice(header);
    let compare = re(&format!(r"(?:==|!=)\s*(-\s*{NUMBER}|{NUMBER})(?![\w.])"));
    let mut found = loops(text, part.opening, part.end);
    found.sort();
    for (lp, opening, close) in found {
        if close < 0 || !statement_start(text, lp) {
            continue;
        }
        for m in finditer(&compare, text, opening, close as usize) {
            let lit = group(text, &m, 1);
            let v = value(lit)?;
            if v == 0 {
                continue;
            }
            for kind in types(v) {
                if kind != "s32" && re(&format!(r"\b{kind}\b")).search(&both, 0).is_none() {
                    continue;
                }
                let declaration: Edit = (part.opening + 1, part.opening + 1, s(&format!("\n    {kind} {local};")));
                let mut a = s(&format!("{local} = "));
                a.extend_from_slice(lit);
                a.extend(s(";\n    "));
                let assign: Edit = (lp, lp, a);
                let (la, lb) = span(&m, 1);
                let used: Edit = (la, lb, s(&local));
                result.push((FAMILY.into(), edit(source, &[declaration, assign, used])));
                if result.len() >= LIMIT {
                    return Some(result);
                }
            }
        }
    }
    let _ = (cs, escape, slice);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_condition_literal_local.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])),
            None => "ni".into(),
        }),
        n if n.starts_with("loop_condition_literal_local.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
