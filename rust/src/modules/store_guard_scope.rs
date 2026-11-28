//! store_guard_scope.py: a guarded store outside every loop wrapped in `do { ... } while (0);`.
//! `_loop_header` is the pure-Python loop (the typed kernel gives the same answers).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, re, rstrip, slice, slice_from};
use super::csource::strip;
use super::cs;

const FAMILY: &str = "store_guard_scope";
const LIMIT: usize = 12;

type Text = Vec<char>;

/// `_loop_header(text)`: `text` ends with `for (...)`, `while (...)` or `do`.
pub fn loop_header(text: &[char]) -> bool {
    let text = rstrip(text);
    if re(r"\bdo$").search(text, 0).is_some() {
        return true;
    }
    if text.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    for position in (0..text.len()).rev() {
        depth += (text[position] == ')') as i64 - (text[position] == '(') as i64;
        if depth == 0 {
            return re(r"\b(?:for|while)\s*$").search(&text[..position], 0).is_some();
        }
    }
    false
}

fn inside_loop(clean: &[char], position: usize, low: usize) -> bool {
    let mut stack: Vec<usize> = vec![];
    for (offset, &c) in slice(clean, low, position).iter().enumerate() {
        if c == '{' {
            stack.push(low + offset);
        } else if c == '}' {
            stack.pop();
        }
    }
    stack.iter().skip(1).any(|&start| loop_header(&clean[..start]))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:volatile|goto|asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let head_rx = re(r"\bif\s*\(");
    let else_rx = re(r"\belse\s*$");
    let stmt_rx = re(r"\s*[^;{}]+;");
    let jump = re(r"\b(?:break|continue|return|goto|case|default)\b");
    let after_else = re(r"\s*else\b");
    let region = slice(clean, part.opening + 1, part.end);
    let mut result = vec![];
    for head in head_rx.find_all(region) {
        let start = part.opening + 1 + head[0].unwrap();
        if else_rx.search(&clean[..start], 0).is_some() || inside_loop(clean, start, part.opening) || loop_header(&clean[..start]) {
            continue;
        }
        let paren = start + (head[1].unwrap() - head[0].unwrap()) - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        let Some(stmt) = stmt_rx.match_at(clean, stop) else { continue };
        let stmt_end = stmt[1].unwrap();
        if jump.search(slice(clean, stop, stmt_end), 0).is_some() {
            continue;
        }
        if after_else.match_at(clean, stmt_end).is_some() || !slice(clean, stop, stmt_end).contains(&'=') {
            continue;
        }
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let lead = &source[line..start];
        let indent: Text = lead.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        if !strip(lead).is_empty() {
            continue;
        }
        let body = &source[start..stmt_end];
        let stripped = strip(body);
        let mut text = cs("do {\n");
        text.extend_from_slice(&indent);
        text.extend(cs("    "));
        for &c in stripped {
            text.push(c);
            if c == '\n' {
                text.extend(cs("    "));
            }
        }
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend(cs("} while (0);"));
        result.push((cs(FAMILY), edit(source, &[(start, stmt_end, text)])));
    }
    result.truncate(LIMIT);
    let _ = slice_from;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_guard_scope.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
