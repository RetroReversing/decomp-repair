//! early_return_guard_block.py: an early `return K;` guard written as the guard block around the rest, with the same
//! `return K;` after it. `None` from `variants`: a case Python reads in its own way (the function body is never closed, so a
//! negative slice index is in play); the caller keeps the Python.
use super::c_scan::{close, enclosing_block, header_before, normal};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, rstrip, slice, slice_from, span};
use super::wave3_m_util::{finditer, fullmatch, strip};

const FAMILY: &str = "early_return_guard_block";
const LIMIT: usize = 6;

fn flip(op: &str) -> &'static str {
    match op {
        "==" => "!=",
        "!=" => "==",
        "<" => ">=",
        ">=" => "<",
        ">" => "<=",
        _ => ">",
    }
}

fn cs(s: &str) -> Vec<char> {
    s.chars().collect()
}

/// `_negate(condition)`.
pub fn negate(condition: &[char]) -> Vec<char> {
    let text = strip(condition);
    let tokens = re(r"[()&|?,]|(==|!=|<=|>=|(?<![<>-])<(?![<=])|(?<![<>-])>(?![>=]))");
    let (mut depth, mut found) = (0i64, vec![]);
    let wrap = |t: &[char]| {
        let mut o = cs("!(");
        o.extend_from_slice(t);
        o.push(')');
        o
    };
    for hit in tokens.find_all(text) {
        let (a, b) = span(&hit, 0);
        match text[a] {
            '(' if b - a == 1 => depth += 1,
            ')' if b - a == 1 => depth -= 1,
            '&' | '|' | '?' | ',' if b - a == 1 => {
                if depth == 0 {
                    return wrap(text);
                }
            }
            _ => {
                if depth == 0 {
                    found.push((a, b));
                }
            }
        }
    }
    if found.len() == 1 {
        let (a, b) = found[0];
        let op: String = text[a..b].iter().collect();
        let mut out = text[..a].to_vec();
        out.extend(flip(&op).chars());
        out.extend_from_slice(&text[b..]);
        return out;
    }
    if found.is_empty() {
        if fullmatch(&[&cs(r"![\w.]+")], 0, text).is_some() {
            return text[1..].to_vec();
        }
        if fullmatch(&[&cs(r"[\w.]+")], 0, text).is_some() {
            let mut out = vec!['!'];
            out.extend_from_slice(text);
            return out;
        }
    }
    wrap(text)
}

/// `_ends_with_return(text)`.
fn ends_with_return(text: &[char]) -> bool {
    for hit in re(r"\breturn\b[^;{}]*;").find_all(text) {
        let (a, b) = span(&hit, 0);
        if !strip(&text[b..]).is_empty() {
            continue;
        }
        let before = rstrip(&text[..a]);
        return before.is_empty() || ";{}:".contains(*before.last().unwrap());
    }
    false
}

fn children(source: &[char], clean: &[char], low: usize, high: usize) -> Option<Vec<(usize, usize, Vec<char>)>> {
    let mut out = vec![];
    let if_rx = re(r"\bif\s*\(");
    let else_end = re(r"\belse\s*$");
    let guard_rx = re(r"\s*(?:\{\s*)?return\s+(-?\s*[A-Za-z_0-9]\w*)\s*;(\s*\})?");
    let brace_rx = re(r"\s*\{");
    let else_rx = re(r"\s*else\b");
    let follow_rx = re(r"\s*else\b|\s*return\s+(-?\s*[A-Za-z_0-9]\w*)\s*;");
    for hit in finditer(&if_rx, clean, low, high) {
        let (h0, h1) = span(&hit, 0);
        let opening = h1 - 1;
        let closing = close(clean, opening as isize, &['('], &[')']).unwrap();
        if closing < 0 || else_end.search(&clean[..h0], 0).is_some() {
            continue;
        }
        let closing = closing as usize;
        let after = slice_from(clean, closing + 1);
        let Some(guard) = guard_rx.match_at(after, 0) else { continue };
        if brace_rx.match_at(after, 0).is_some() != guard[4].is_some() {
            continue;
        }
        let value = normal(group(after, &guard, 1));
        let end = closing + 1 + guard[1].unwrap();
        if else_rx.match_at(slice_from(clean, end), 0).is_some() {
            continue;
        }
        let owner = enclosing_block(clean, h0 as isize, low as isize)?;
        let (owner_close, add_return);
        if owner < 0 {
            let c = close(clean, low as isize - 1, &['{'], &['}'])?;
            if c < 0 {
                return None;
            }
            owner_close = c as usize;
            add_return = true;
        } else {
            let c = close(clean, owner, &['{'], &['}'])?;
            let hb = header_before(clean, owner)?;
            if c < 0 || !hb.starts_with(&cs("if")) {
                continue;
            }
            owner_close = c as usize;
            let rest = slice_from(clean, owner_close + 1);
            let Some(follow) = follow_rx.match_at(rest, 0) else { continue };
            if follow[2].is_none() || normal(group(rest, &follow, 1)) != value {
                continue;
            }
            add_return = false;
        }
        let rest = slice(clean, end, owner_close);
        if strip(rest).is_empty() || !ends_with_return(rest) {
            continue;
        }
        let negated = negate(slice(source, opening + 1, closing));
        let rest_source = slice(source, end, owner_close);
        let line = source[..h0].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let indent: Vec<char> = source[line..h0].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let mut new = cs("if (");
        new.extend_from_slice(&negated);
        new.extend(")\n".chars());
        new.extend_from_slice(&indent);
        new.push('{');
        new.extend_from_slice(rstrip(rest_source));
        new.push('\n');
        new.extend_from_slice(&indent);
        new.push('}');
        if add_return {
            new.push('\n');
            new.extend_from_slice(&indent);
            new.extend(cs("return "));
            new.extend_from_slice(&value);
            new.push(';');
        }
        new.extend_from_slice(&rest_source[rstrip(rest_source).len()..]);
        out.push((h0, owner_close, new));
    }
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let items = children(source, &part.clean, part.opening + 1, part.end)?;
    Some(items.into_iter().take(LIMIT).map(|item| (FAMILY.to_string(), edit(source, &[item]))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "early_return_guard_block.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        "early_return_guard_block._negate" => Some(s(&negate(&text(a[0])))),
        _ => None,
    }
}
