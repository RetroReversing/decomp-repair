//! duplicate_return_node_repairs.py: m2c's "Duplicate return node" `goto`, as the early return the source had.
//! `None` from `variants`: Python raises (an unclosed block where it indexes `block_end - 1`); the caller keeps the Python.
use super::csource::{blank, find, splitlines_keep};
use super::pattern_repairs::{close, negate, re, re_m, rstrip, slice, slice_from, span, group};
use super::wave3_m_util::{finditer, strip};
use super::escape;

const FAMILY: &str = "duplicate_return_node";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_opening(text, at)`: the `{` of the block that contains position `at`.
fn opening_of(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in (0..=at.min(text.len().saturating_sub(1))).rev() {
        if text[i] == '}' {
            depth += 1;
        } else if text[i] == '{' {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
    }
    None
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Vec<char> {
    let mut out: Vec<char> = vec![];
    for w in t.split(|c| crate::scan::py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn cat(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn cs(s: &str) -> Vec<char> {
    s.chars().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = slice(&clean, sp.0, sp.1).iter().position(|c| *c == '{').map(|p| p + sp.0) else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    let region = slice(&clean, opening, end);
    let goto = re(r"\bgoto\s+(\w+)\s*;");
    let after_rx = re(r"\s*(?:/\*[^\n]*?\*/\s*)?return\s+(?P<value>[^;]+);");
    let else_rx = re(r"\s*else\b");
    let g_value = after_rx.names["value"];
    let mut result: Vec<(String, Vec<char>)> = vec![];
    for jump in goto.find_all(region) {
        let label = group(region, &jump, 1).to_vec();
        let (j0, j1) = span(&jump, 0);
        let at = opening + j0;
        let same = re(&format!(r"\bgoto\s+{}\s*;", esc(&label)));
        if same.find_all(region).len() != 1 {
            continue;
        }
        let Some(block) = opening_of(&clean, at) else { continue };
        if block == opening {
            continue;
        }
        let block_end = close(&clean, block, '{', '}')?;
        if !strip(slice(&clean, opening + j1, block_end - 1)).is_empty() {
            continue;
        }
        let cond_close = rstrip(&clean[..block]).len();
        if clean[cond_close - 1] != ')' {
            continue;
        }
        let (mut depth, mut cond_open) = (0i64, None);
        for i in (0..cond_close).rev() {
            depth += (clean[i] == ')') as i64 - (clean[i] == '(') as i64;
            if depth == 0 {
                cond_open = Some(i);
                break;
            }
        }
        let Some(cond_open) = cond_open else { continue };
        let Some(keyword) = re(r"\bif\s*$").search(&clean[..cond_open], 0) else { continue };
        if else_rx.match_at(slice_from(&clean, block_end), 0).is_some() {
            continue;
        }
        let Some(after) = after_rx.match_at(&clean, block_end) else { continue };
        let landing = re_m(&format!(r"^[ \t]*{}:[ \t]*\n[ \t]*return\s+(?P<value>[^;]+);", esc(&label)));
        let Some(land) = finditer(&landing, &clean, opening, end).into_iter().next() else { continue };
        let lg = landing.names["value"];
        if squeeze(group(&clean, &after, g_value)) != squeeze(group(&clean, &land, lg)) {
            continue;
        }
        let (v0, v1) = span(&after, g_value);
        let value = strip(slice(source, v0, v1));
        let cond = strip(slice(source, cond_open + 1, cond_close - 1));
        let inverse = match negate(cond) {
            Some(n) if !n.is_empty() => n,
            _ => cat(&[&cs("!("), cond, &cs(")")]),
        };
        let kstart = keyword[0].unwrap();
        let line = clean[..kstart].iter().rposition(|c| *c == '\n').map_or(0, |p| p + 1);
        let ind: Vec<char> = clean[line..].iter().take_while(|c| **c == ' ' || **c == '\t').copied().collect();
        let inner = rstrip(slice(source, block + 1, at));
        let prefix = cat(&[&ind, &cs("    ")]);
        let mut inner_out: Vec<char> = vec![];
        for l in splitlines_keep(inner) {
            if l.starts_with(&prefix) {
                inner_out.extend_from_slice(&l[4..]);
            } else {
                inner_out.extend_from_slice(l);
            }
        }
        let replacement = cat(&[&cs("if ("), &inverse, &cs(") {\n"), &ind, &cs("    return "), value, &cs(";\n"), &ind, &cs("}"), rstrip(&inner_out), &cs("\n")]);
        let mut text = cat(&[slice(source, 0, kstart), &replacement, slice_from(source, after[1].unwrap())]);
        let cut = re_m(&format!(r"^[ \t]*{}:[ \t]*\n", esc(&label)));
        if let Some(c) = cut.search(&text, 0) {
            text = cat(&[slice(&text, 0, c[0].unwrap()), slice_from(&text, c[1].unwrap())]);
        }
        result.push((FAMILY.to_string(), text));
    }
    result.truncate(2);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "duplicate_return_node_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
