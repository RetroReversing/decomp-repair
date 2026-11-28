//! call_operand_eval_order.py: the two call-making operands of an assignment's sum, difference or product swapped.
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const LIMIT: usize = 12;
const NOT_CALLS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}

/// Python `str.isupper` on a name: some cased character and none lower-case.
fn isupper(t: &[char]) -> bool {
    t.iter().any(|c| c.is_uppercase()) && !t.iter().any(|c| c.is_lowercase())
}

fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |i| i + 1);
    &t[a..b]
}
fn rstrip(t: &[char]) -> &[char] {
    &t[..t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |i| i + 1)]
}

/// `_has_call`: a `name(` that is neither a keyword nor an upper-case macro.
pub fn has_call(text: &[char]) -> bool {
    for m in re(r"\b([A-Za-z_]\w*)\s*\(").find_all(text) {
        let name = &text[m[2].unwrap()..m[3].unwrap()];
        let n: String = name.iter().collect();
        if NOT_CALLS.contains(&n.as_str()) || isupper(name) {
            continue;
        }
        return true;
    }
    false
}

/// `_strip_outer`: `(A - B)` -> `A - B` when the outer parentheses enclose the whole text.
pub fn strip_outer(text: &[char]) -> Text {
    let mut body = strip(text);
    while body.first() == Some(&'(') && body.last() == Some(&')') {
        let mut depth = 0i64;
        for (i, &ch) in body.iter().enumerate() {
            depth += (ch == '(') as i64;
            depth -= (ch == ')') as i64;
            if depth == 0 && i != body.len() - 1 {
                return body.to_vec();
            }
        }
        body = strip(&body[1..body.len() - 1]);
    }
    body.to_vec()
}

/// `_split`: the last top-level binary `+`/`-` of `expr`, else its last top-level `*`: `(left, op, right)`.
pub fn split(expr: &[char]) -> Option<(Text, char, Text)> {
    let operand_end = re(r"[\w)\].]");
    let exp = re(r"\d[eE]\Z");
    for wanted in ["+-", "*"] {
        let mut depth = 0i64;
        let mut found: Option<usize> = None;
        let mut i = 0usize;
        while i < expr.len() {
            let ch = expr[i];
            if ch == '(' || ch == '[' {
                depth += 1;
            } else if ch == ')' || ch == ']' {
                depth -= 1;
            } else if depth == 0 && wanted.contains(ch) {
                let nxt = expr.get(i + 1).copied();
                let pair = if i > 0 { Some((expr[i - 1], ch)) } else { None };
                let nxt_special = matches!(nxt, Some('+') | Some('-') | Some('=') | Some('>'));
                if nxt_special || matches!(pair, Some(('+', '+')) | Some(('-', '-')) | Some(('-', '>'))) {
                    i += if nxt_special { 2 } else { 1 };
                    continue;
                }
                let prev = rstrip(&expr[..i]);
                if let Some(&last) = prev.last() {
                    if operand_end.match_at(&[last], 0).is_some() && exp.search(prev, 0).is_none() {
                        found = Some(i);
                    }
                }
            }
            i += 1;
        }
        if let Some(f) = found {
            let (left, right) = (strip(&expr[..f]), strip(&expr[f + 1..]));
            if !left.is_empty() && !right.is_empty() {
                return Some((left.to_vec(), expr[f], right.to_vec()));
            }
        }
    }
    None
}

/// `_statements`: `(start, end)` of each `lhs op= rhs;` statement's right-hand side.
pub fn statements(source: &[char]) -> Vec<(usize, usize)> {
    let assign = re(r"(?<![=!<>+\-*/%&|^])([+\-]?=)(?!=)");
    let mut out = vec![];
    for m in assign.find_all(source) {
        let start = m[1].unwrap();
        let mut depth = 0i64;
        let mut i = start;
        while i < source.len() {
            let ch = source[i];
            if ch == '(' || ch == '[' || ch == '{' {
                depth += 1;
            } else if ch == ')' || ch == ']' || ch == '}' {
                depth -= 1;
                if depth < 0 {
                    break;
                }
            } else if ch == ';' && depth == 0 {
                out.push((start, i));
                break;
            } else if ch == '{' || ch == '}' || (ch == ',' && depth == 0) {
                break;
            }
            i += 1;
        }
    }
    out
}

/// `variants(source, name, header='')`: `[(family, source)]`.
pub fn variants(source: &[char]) -> Vec<(Text, Text)> {
    let mut out = vec![];
    for (start, end) in statements(source) {
        let rhs = &source[start..end];
        let Some((left, op, right)) = split(&strip_outer(rhs)) else { continue };
        if !(has_call(&left) && has_call(&right)) {
            continue;
        }
        let mut swapped: Text = vec![];
        if op == '-' {
            swapped.extend(cs("-("));
            swapped.extend(&right);
            swapped.extend(cs(") + "));
            swapped.extend(&left);
        } else {
            swapped.extend(&right);
            swapped.extend([' ', op, ' ']);
            swapped.extend(&left);
        }
        let lead_len = rhs.iter().position(|&c| !py_isspace(c)).unwrap_or(rhs.len());
        let mut new: Text = source[..start].to_vec();
        new.extend(&rhs[..lead_len]);
        new.extend(swapped);
        new.extend(&source[end..]);
        out.push((cs("call_operand_eval_order"), new));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_operand_eval_order.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
