//! default_before_test.py: the `then` arm's constant written before the inverted test, as the default the other arm overwrites.
//! Complete for every argument.
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, close_paren, finditer, negate, re, re_m, rstrip, slice, slice_from, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "default_before_test";
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

/// `_enclosing(clean, opening, at)`.
fn enclosing(clean: &[char], opening: usize, at: usize) -> usize {
    let mut stack: Vec<usize> = vec![];
    for (i, &c) in slice(clean, opening, at).iter().enumerate() {
        if c == '{' { stack.push(opening + i); } else if c == '}' { stack.pop(); }
    }
    stack.last().copied().unwrap_or(opening)
}

/// `clean.rfind(mark, lo, hi)` as an index or -1.
fn rfind_in(clean: &[char], mark: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(clean.len());
    if lo >= hi { return -1; }
    (lo..hi).rev().find(|&i| clean[i] == mark).map_or(-1, |i| i as isize)
}

/// `_head(clean, opening, block)`.
fn head(clean: &[char], opening: usize, block: usize) -> Option<usize> {
    if block == opening { return None; }
    let start = (";{}".chars().map(|m| rfind_in(clean, m, opening, block)).max().unwrap() + 1) as usize;
    let h = re(r"\s*").match_at(clean, start)?[1].unwrap();
    re(r"if\s*\(").match_at(slice(clean, h, block), 0).map(|_| h)
}

/// `_hoisted(source, clean, block, stop, at, indent)`.
fn hoisted(source: &[char], clean: &[char], block: usize, stop: usize, at: usize, indent: &[char]) -> Option<Text> {
    let inner = slice(clean, block + 1, stop.saturating_sub(1));
    let last = re(&format!(r"\n[ \t]*({IDENT})\s*=\s*{LITERAL}\s*;\s*$")).search(inner, 0)?;
    let (ls, le) = span(&last, 0);
    if block + 1 + ls < at { return None; }
    let local: String = inner[last[2].unwrap()..last[3].unwrap()].iter().collect();
    if re(&format!(r"(?<![\w.>]){local}\b")).find_all(inner).len() != 1
        || re(&format!(r"(?&)\s*{local}\b(?!\s*&)")).search(clean, 0).is_some()
        || re_m(&format!(r"^[ \t]*(?:[\w ]+?[ \t*]+){local}\s*;|[(,][^(),;]*[ *]{local}\s*[,)]")).search(clean, 0).is_none() { return None; }
    let (start, end) = (block + 1 + ls, block + 1 + le);
    let statement = strip(slice(source, start, end));
    let closing = slice(source, start, end);
    let trimmed = rstrip(closing).len();
    let mut kept: Text = slice(source, 0, start).to_vec();
    kept.extend_from_slice(&closing[trimmed..]);
    kept.extend_from_slice(slice_from(source, end));
    let mut out = slice(&kept, 0, block + 1).to_vec();
    out.push('\n');
    out.extend_from_slice(indent);
    out.extend_from_slice(statement);
    out.extend_from_slice(slice_from(&kept, block + 1));
    Some(out)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let Some(opening) = opening else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let mut result: Vec<Text> = vec![];
    let ifr = re_m(r"^(?P<indent>[ \t]*)if\s*\(");
    let g_indent = ifr.names["indent"];
    let arm_re = re(&format!(r"\s*\{{\s*(?P<local>{IDENT})\s*=\s*(?P<value>{LITERAL})\s*;\s*\}}\s*else\s*\{{"));
    let (a_local, a_value) = (arm_re.names["local"], arm_re.names["value"]);
    for hit in finditer(&ifr, &clean, 0, end) {
        let (hs, he) = span(&hit, 0);
        if hs < opening { continue; }
        let paren = he - 1;
        let shut = close_paren(&clean, paren);
        let arm = arm_re.match_at(&clean, shut.unwrap_or(end));
        let (Some(shut), Some(arm)) = (shut, arm) else { continue };
        let local: Text = arm[2 * a_local].map(|s| clean[s..arm[2 * a_local + 1].unwrap()].to_vec()).unwrap();
        let value: Text = clean[arm[2 * a_value].unwrap()..arm[2 * a_value + 1].unwrap()].to_vec();
        let brace = arm[1].unwrap() - 1;
        let Some(stop) = close(&clean, brace, '{', '}') else { continue };
        let l: String = local.iter().collect();
        if re(&format!(r"\s*{l}\s*=(?!=)")).match_at(slice(&clean, brace + 1, stop), 0).is_none()
            || re(&format!(r"(?<![\w.>]){l}\b|\+\+|--|(?<![=!<>])=(?!=)")).search(slice(&clean, paren, shut), 0).is_some() { continue; }
        let indent: Text = clean[hit[2 * g_indent].unwrap()..hit[2 * g_indent + 1].unwrap()].to_vec();
        let condition = strip(slice(source, paren + 1, shut - 1));
        let test = match negate(condition) {
            Some(t) if !t.is_empty() => t,
            _ => [cs("!("), condition.to_vec(), cs(")")].concat(),
        };
        let mut moved: Text = slice(source, 0, hs).to_vec();
        moved.extend_from_slice(&indent);
        moved.extend_from_slice(&local);
        moved.extend(cs(" = "));
        moved.extend_from_slice(&value);
        moved.extend(cs(";\n"));
        moved.extend_from_slice(&indent);
        moved.extend(cs("if ("));
        moved.extend_from_slice(&test);
        moved.extend(cs(") {"));
        moved.extend_from_slice(slice(source, brace + 1, stop));
        moved.extend_from_slice(slice_from(source, stop));
        result.push(moved.clone());
        let block = enclosing(&clean, opening, hs);
        let Some(h) = head(&clean, opening, block) else { continue };
        let text = blank(&moved);
        let closing = close(&text, block, '{', '}');
        let top = closing.and_then(|c| hoisted(&moved, &text, block, c, hs, &indent));
        let line = (rfind_in(&moved, '\n', 0, h) + 1) as usize;
        let margin: Text = slice(&moved, line, h).to_vec();
        let mut children: Vec<Text> = top.iter().cloned().collect();
        children.push(moved.clone());
        for child in children {
            if Some(&child) == top.as_ref() { result.push(child.clone()); }
            let mut o = slice(&child, 0, line).to_vec();
            o.extend_from_slice(&margin);
            o.extend(cs("do { } while (0);\n"));
            o.extend_from_slice(slice_from(&child, line));
            result.push(o);
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for r in result { if !uniq.contains(&r) { uniq.push(r); } }
    uniq.truncate(8);
    uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_before_test.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
