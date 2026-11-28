//! arm_label_share_repairs.py: an if/else arm that repeats a labelled statement becomes `goto label;`.
//! Complete; `variants` answers `None` only where Python would raise (the `index` lookup of the statement's first word).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, rstrip, slice};
use super::wave3_m_util::{grp, span};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "arm_label_share";
const LIMIT: usize = 8;

fn ch(t: &[char], i: usize) -> Option<char> {
    t.get(i).copied()
}

fn starts_at(t: &[char], i: usize, w: &str) -> bool {
    let w = cs(w);
    i + w.len() <= t.len() && t[i..i + w.len()] == w[..]
}

/// `_python_match`: the `}` closing the `{` at `opening`.
fn matching(clean: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in opening..clean.len() {
        if clean[index] == '{' {
            depth += 1;
        } else if clean[index] == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

/// `_python_opener`: the `{` opening the `}` at `close_at`.
fn opener(clean: &[char], close_at: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut index = close_at as isize;
    while index >= 0 {
        let i = index as usize;
        if i < clean.len() {
            if clean[i] == '}' {
                depth += 1;
            } else if clean[i] == '{' {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
        }
        index -= 1;
    }
    None
}

/// `_flow_end(clean, position, limit)`: `Some(Some(offset))`, or `Some(None)` where Python returns None.
fn flow_end(clean: &[char], position: usize, limit: usize) -> Option<usize> {
    let loops = re(r"\b(?:for|while|switch)\s*\([^{};]*\)$|\bdo$");
    let mut index = position;
    while index < limit {
        while index < limit && index < clean.len() && py_isspace(clean[index]) {
            index += 1;
        }
        if ch(clean, index) == Some('}') {
            let op = opener(clean, index);
            let head: Text = match op {
                Some(o) => rstrip(slice(clean, o.saturating_sub(160), o)).to_vec(),
                None => vec![],
            };
            if op.is_none() || loops.search(&head, 0).is_some() {
                return None;
            }
            index += 1;
        } else if starts_at(clean, index, "else") && !(ch(clean, index + 4).map_or(false, |c| c == '_' || crate::scan::py_isalnum(c))) {
            index += 4;
            while index < limit && index < clean.len() && py_isspace(clean[index]) {
                index += 1;
            }
            if ch(clean, index) == Some('{') {
                let closing = matching(clean, index)?;
                index = closing + 1;
            } else {
                let end = clean.iter().skip(index).position(|&c| c == ';').map(|p| p + index);
                match end {
                    None => return None,
                    Some(e) => {
                        if clean[index..e].contains(&'{') {
                            return None;
                        }
                        index = e + 1;
                    }
                }
            }
        } else {
            return Some(index);
        }
    }
    Some(index)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let (clean, end) = (&part.clean, part.end);
    let label_re = re(&format!(r"(?<![\w.>:])(?P<label>{IDENT})\s*:(?!:)\s*(?P<statement>[^;{{}}:]+;)"));
    let mut bad = cs(r"\b(?:goto|return)\b|\?|\b");
    bad.extend(escape(name));
    bad.extend(cs(r"\b"));
    let bad_re = rx(&[&bad], 0);
    let heads = re(r"\bif\s*\(");
    let mut result: Vec<(String, Text)> = vec![];
    for label in finditer(&label_re, clean, part.opening, end) {
        let lname = grp(clean, &label, 1).unwrap();
        let stmt_raw = grp(clean, &label, 2).unwrap();
        if ["case", "default", "else", "return", "goto"].iter().any(|k| lname == &cs(k)[..]) || bad_re.search(stmt_raw, 0).is_some() {
            continue;
        }
        let (lstart, lend) = (label[0].unwrap(), label[1].unwrap());
        let statement: Text = {
            let mut a = 0;
            let mut b = stmt_raw.len();
            while a < b && py_isspace(stmt_raw[a]) { a += 1; }
            while b > a && py_isspace(stmt_raw[b - 1]) { b -= 1; }
            stmt_raw[a..b].to_vec()
        };
        let Some(flow) = flow_end(clean, lend, end) else { continue };
        // re.sub(r'\\\s+', r'\\s*', re.escape(statement))
        let esc = escape(&statement);
        let mut flex: Text = cs(r"{\s*");
        let mut i = 0;
        while i < esc.len() {
            if esc[i] == '\\' && i + 1 < esc.len() && py_isspace(esc[i + 1]) {
                i += 1;
                while i < esc.len() && py_isspace(esc[i]) { i += 1; }
                flex.extend(cs(r"\s*"));
            } else {
                flex.push(esc[i]);
                i += 1;
            }
        }
        flex.extend(cs(r"\s*}"));
        let pattern = rx(&[&flex], 0);
        for arm in finditer(&pattern, clean, part.opening, end) {
            let (astart, aend) = (arm[0].unwrap(), arm[1].unwrap());
            if (astart <= lend && lend <= aend) || (astart <= lstart && lstart <= aend) {
                continue;
            }
            let head = rstrip(slice(clean, astart.saturating_sub(160), astart));
            let ends_else = head.len() >= 4 && head[head.len() - 4..] == cs("else")[..];
            if !((head.last() == Some(&')') && heads.search(head, 0).is_some()) || ends_else) {
                continue;
            }
            if flow_end(clean, aend, end) != Some(flow) {
                continue;
            }
            let inner = astart + 1;
            let word: Text = {
                let mut a = 0;
                while a < statement.len() && py_isspace(statement[a]) { a += 1; }
                let mut b = a;
                while b < statement.len() && !py_isspace(statement[b]) { b += 1; }
                statement[a..b].to_vec()
            };
            let first = match (inner..clean.len()).find(|&k| k + word.len() <= clean.len() && clean[k..k + word.len()] == word[..]) {
                Some(f) => f,
                None => return None,
            };
            let mut text = cs("goto ");
            text.extend_from_slice(lname);
            text.push(';');
            result.push((FAMILY.to_string(), edit(source, &[(first, aend - 1, text)])));
            if result.len() >= LIMIT {
                return Some(result);
            }
        }
    }
    let _ = span;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_label_share_repairs.variants" => {
            let r = match variants(&text(a[0]), &text(a[1])) {
                Some(r) => r,
                None => return Some("ni".to_string()),
            };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
