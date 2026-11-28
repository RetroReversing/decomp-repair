//! negated_guard_unnest.py: m2c's nest of negated guards, written back as the flat chain of early returns it came from.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, negate, re, re_m, rstrip, slice, slice_from, span};
use super::{cs, escape};
use crate::scan::py_isspace;

const FAMILY: &str = "negated_guard_unnest";

type Text = Vec<char>;

fn s(t: &str) -> Text {
    t.chars().collect()
}

/// `_depth(clean, at)`.
fn depth(clean: &[char], at: usize) -> i64 {
    let head = &clean[..at.min(clean.len())];
    head.iter().filter(|&&c| c == '{').count() as i64 - head.iter().filter(|&&c| c == '}').count() as i64
}

/// `_ends_in_return(block)`.
fn ends_in_return(block: &[char]) -> bool {
    let Some(m) = re(r"\breturn\b[^;{}]*;\s*\Z").search(block, 0) else { return false };
    let at = m[0].unwrap();
    depth(block, at) == 0 && re(r"(?:\)|\belse)\s*\Z").search(&block[..at], 0).is_none()
}

/// `_shift(text, indent)`.
fn shift(text: &[char], indent: &[char]) -> Text {
    let (mut a, mut b) = (0, text.len());
    while a < b && text[a] == '\n' {
        a += 1;
    }
    while b > a && text[b - 1] == '\n' {
        b -= 1;
    }
    let trimmed = rstrip(&text[a..b]);
    let lines: Vec<&[char]> = trimmed.split(|&c| c == '\n').collect();
    let lead = |l: &[char]| l.iter().take_while(|&&c| py_isspace(c)).count();
    let blank_line = |l: &[char]| l.iter().all(|&c| py_isspace(c));
    let width = lines.iter().filter(|l| !blank_line(l)).map(|l| lead(l)).min().unwrap_or(0);
    let mut out: Text = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        if !blank_line(l) {
            out.extend_from_slice(indent);
            out.extend_from_slice(slice_from(l, width));
        }
    }
    out.push('\n');
    out
}

/// `_flip(body, void, limit)`: (new body, guards exchanged).
fn flip(body: &[char], void: bool, limit: usize) -> (Text, usize) {
    let clean = blank(body);
    let guard_re = re_m(r"^([ \t]*)if\s*\(");
    let opening_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    let declaration = re(r"^\s*(?!return\b|goto\b|else\b)(?:[A-Za-z_]\w*[\s*]+)+[A-Za-z_]\w*\s*(?:=|;|\[|,)");
    let label = re_m(r"^\s*(?:case\b[^:]*|default|[A-Za-z_]\w*)\s*:(?!:)");
    let hash = re_m(r"^\s*#");
    for guard in guard_re.find_all(&clean) {
        let gstart = guard[0].unwrap();
        if depth(&clean, gstart) != 0 {
            continue;
        }
        let cond_close = close_paren(&clean, guard[1].unwrap() - 1);
        let opening = opening_re.match_at(&clean, cond_close.unwrap_or(clean.len()));
        let (Some(cond_close), Some(opening)) = (cond_close, opening) else { continue };
        let oend = opening[1].unwrap();
        let Some(end) = close(&clean, oend - 1, '{', '}') else { continue };
        if else_re.match_at(slice_from(&clean, end), 0).is_some() {
            continue;
        }
        let block = slice(body, oend, end - 1);
        let mut tail: Text = slice_from(body, end).to_vec();
        let clean_block = slice(&clean, oend, end - 1);
        let clean_tail = slice_from(&clean, end);
        let mut joined = clean_block.to_vec();
        joined.push('\n');
        joined.extend_from_slice(clean_tail);
        if re(r"\bif\s*\(").search(clean_block, 0).is_none()
            || !ends_in_return(clean_block)
            || strip(clean_tail).is_empty()
            || declaration.match_at(clean_block, 0).is_some()
            || label.search(&joined, 0).is_some()
            || hash.search(&joined, 0).is_some()
        {
            continue;
        }
        let indent = group(&clean, &guard, 1);
        if !ends_in_return(clean_tail) {
            if !void {
                continue;
            }
            let mut t = rstrip(&tail).to_vec();
            t.push('\n');
            t.extend_from_slice(indent);
            t.extend(s("return;\n"));
            tail = t;
        }
        let condition = strip(slice(body, guard[1].unwrap(), cond_close - 1));
        let inverse = if re(r"==|!=").search(condition, 0).is_some() { negate(condition) } else { None };
        let (mut rest, mut count) = (block.to_vec(), 0);
        if limit > 1 {
            let r = flip(block, void, limit - 1);
            rest = r.0;
            count = r.1;
        }
        let mut out: Text = body[..gstart].to_vec();
        out.extend_from_slice(indent);
        out.extend(s("if ("));
        match inverse {
            Some(i) if !i.is_empty() => out.extend(i),
            _ => {
                out.extend(s("!("));
                out.extend_from_slice(condition);
                out.push(')');
            }
        }
        out.extend(s(") {\n"));
        let mut deeper = indent.to_vec();
        deeper.extend(s("    "));
        out.extend(shift(&tail, &deeper));
        out.extend_from_slice(indent);
        out.extend(s("}\n"));
        out.extend(shift(&rest, indent));
        return (out, count + 1);
    }
    (body.to_vec(), 0)
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some(sp) = find(source, name) else { return result };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return result };
    let Some(end) = close(&clean, opening, '{', '}') else { return result };
    let last: Text = {
        let n: String = name.iter().collect();
        n.rsplit("::").next().unwrap().chars().collect()
    };
    let void = re(&format!(r"\bvoid\s+(?:[\w~<>]+::)*{}\s*\(", escape(&last).iter().collect::<String>())).search(slice(&clean, sp.0, opening), 0).is_some();
    let body = &source[opening + 1..end - 1];
    for limit in (1..=8).rev() {
        let (changed, count) = flip(body, void, limit);
        let mut child: Text = source[..opening + 1].to_vec();
        child.extend_from_slice(rstrip(&changed));
        child.push('\n');
        child.extend_from_slice(&source[end - 1..]);
        if count > 0 && !result.iter().any(|r| r.1 == child) {
            result.push((FAMILY.into(), child));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "negated_guard_unnest.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s_(&cs(f)), s_(t)])))
        }
        n if n.starts_with("negated_guard_unnest.") => Some("ni".into()),
        _ => None,
    }
}

fn s_(t: &[char]) -> String {
    super::fmt::s(t)
}
