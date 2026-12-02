//! else_tail_into_arms.py: the statements after a two-arm `if`/`else` whose arms end with the same call, written at
//! the end of both arms. `variants` returns `None` ("keep the Python") only when an edit would start at line 0 (Python
//! would pass a negative offset).
use super::csource::splitlines_keep;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, find_text, lstrip, re, rstrip, slice, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "else_tail_into_arms";
const LIMIT: usize = 6;
const MAX_TAIL_LINES: usize = 40;

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_open_of(clean, closing)`.
fn open_of(clean: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for pos in (0..=closing.min(clean.len().saturating_sub(1))).rev() {
        match clean[pos] {
            '}' => depth += 1,
            '{' => {
                depth -= 1;
                if depth == 0 {
                    return Some(pos);
                }
            }
            _ => {}
        }
    }
    None
}

/// `_block_end(clean, start, limit)`.
fn block_end(clean: &[char], start: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in slice(clean, start, limit).iter().enumerate() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            if depth == 0 {
                return Some(start + k);
            }
            depth -= 1;
        }
    }
    None
}

/// `_last_statement(arm)`.
fn last_statement(arm: &[char]) -> Option<Text> {
    let text = rstrip(arm);
    if text.last() != Some(&';') {
        return None;
    }
    let (mut depth, mut start) = (0i64, 0usize);
    for (pos, &c) in text[..text.len() - 1].iter().enumerate() {
        if c == '(' || c == '{' {
            depth += 1;
        } else if c == ')' || c == '}' {
            depth -= 1;
        } else if c == ';' && depth == 0 {
            start = pos + 1;
        }
    }
    if let Some(r) = text.iter().rposition(|&c| c == '}') {
        if r > start {
            start = r + 1;
        }
    }
    Some(strip(&text[start..]).to_vec())
}

/// `_indent(text, extra)`.
fn indent(text: &[char], extra: &str) -> Text {
    let mut out = vec![];
    for line in splitlines_keep(text) {
        if !strip(line).is_empty() {
            out.extend(cs(extra));
        }
        out.extend_from_slice(line);
    }
    out
}

fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `_children(source, name)`: `None` to keep the Python.
fn children(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut result: Vec<(String, Text)> = vec![];
    let else_re = re(r"\belse\s*\{");
    let ident = IDENT;
    let call = re(&format!(r"{ident}\s*\("));
    let bad_tail = re(&format!(r"(?m)^\s*{ident}\s*:(?!:)|\b(?:case|default|goto|return)\b"));
    let decl_tail = re(&format!(r"(?m)^\s*(?:const\s+)?(?:struct\s+)?{ident}\s+\**\s*{ident}\s*(?:\[[^\]]*\])?\s*;"));
    let _ = escape;
    for hit in else_re.find_all(slice(clean, part.opening + 1, part.end)) {
        let else_open = part.opening + 1 + hit[1].unwrap() - 1;
        let Some(else_close) = close(clean, else_open, '{', '}') else { continue };
        let before = rstrip(&clean[..part.opening + 1 + hit[0].unwrap()]);
        if before.last() != Some(&'}') {
            continue;
        }
        let then_close = before.len() - 1;
        let Some(then_open) = open_of(clean, then_close) else { continue };
        if then_open <= part.opening {
            continue;
        }
        if rstrip(&clean[..then_open]).last() != Some(&')') {
            continue;
        }
        let then_arm = &clean[then_open + 1..then_close];
        let else_arm = slice(clean, else_open + 1, else_close - 1);
        let (last_then, last_else) = (last_statement(then_arm), last_statement(else_arm));
        let Some(last_then) = last_then else { continue };
        if last_then.is_empty() || Some(&last_then) != last_else.as_ref() || call.match_at(&last_then, 0).is_none() {
            continue;
        }
        let Some(end) = block_end(clean, else_close, part.end) else { continue };
        let tail = slice(clean, else_close, end);
        if strip(tail).is_empty() || !matches!(rstrip(tail).last(), Some(';') | Some('}')) {
            continue;
        }
        if tail.iter().filter(|&&c| c == '\n').count() > MAX_TAIL_LINES || bad_tail.search(tail, 0).is_some() || decl_tail.search(tail, 0).is_some() {
            continue;
        }
        let original = slice(source, else_close, end);
        let (mut a, mut b) = (0, original.len());
        while a < b && original[a] == '\n' {
            a += 1;
        }
        while b > a && original[b - 1] == '\n' {
            b -= 1;
        }
        let lines = &original[a..b];
        if strip(lines).is_empty() {
            continue;
        }
        let mut arm_tail: Text = vec!['\n'];
        arm_tail.extend(rstrip(&indent(lines, "  ")));
        let then_ws = &source[rfind_nl(source, then_close)..then_close];
        let else_ws = &source[rfind_nl(source, else_close - 1)..else_close - 1];
        if !strip(then_ws).is_empty() || !strip(else_ws).is_empty() {
            continue;
        }
        let line_start = rfind_nl(source, then_close);
        let else_line = rfind_nl(source, else_close - 1);
        if line_start == 0 || else_line == 0 {
            return None;
        }
        let last = if original.contains(&'\n') {
            let mut r = vec!['\n'];
            r.extend_from_slice(&source[rfind_nl(source, end)..end]);
            r
        } else {
            vec![]
        };
        let edits: Vec<Edit> = vec![
            (line_start - 1, line_start - 1, arm_tail.clone()),
            (else_line - 1, else_line - 1, arm_tail.clone()),
            (else_close, end, last),
        ];
        result.push((FAMILY.into(), edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    let _ = find_text;
    Some(result)
}

/// `variants(source, name, header='')`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut out = children(source, name)?;
    if out.len() > 1 {
        let mut combined = source.to_vec();
        for _ in 0..LIMIT {
            let step = children(&combined, name)?;
            if step.is_empty() {
                break;
            }
            combined = step[0].1.clone();
        }
        if !out.iter().any(|(_, t)| *t == combined) {
            out.push((FAMILY.into(), combined));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_tail_into_arms.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
