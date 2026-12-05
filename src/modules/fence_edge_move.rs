//! fence_edge_move.py: one edge of a `do { } while (0)` fence moved by a statement. Complete; `ni` where the Python
//! raises (an IndexError inside `_statement_end`). Needs `statement_scope_weight::{statement_end, breaks_out}` public.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{close, finditer, re, rstrip, slice};
use super::statement_scope_weight::{breaks_out, statement_end};
use super::cs;

type Text = Vec<char>;

const FAMILY_OUT: &str = "fence_edge_out";
const FAMILY_IN: &str = "fence_edge_in";
const LIMIT: usize = 48;

const NOT_PLAIN: &str = r"(?:if|else|for|while|do|switch|case|default|return|goto|break|continue|typedef|static|extern|struct|union|enum|const|volatile|register|unsigned|signed)\b|[A-Za-z_]\w*\s*:(?!:)|[A-Za-z_]\w*(?:\s+\**\s*|\s*\*+\s+)[A-Za-z_]\w*\s*(?:\[|=|;|,)";

/// `_SOLID.search(clean, at, stop)`: the first non-whitespace character in `clean[at:stop]`.
fn solid(clean: &[char], at: usize, stop: usize) -> Option<usize> {
    if at > stop.min(clean.len()) {
        return None;
    }
    re(r"\S").search_from(&clean[..stop.min(clean.len())], at, false).map(|m| m[0].unwrap())
}

/// `_plain(clean, start, end)`: one expression statement (no braces, keyword, label or declaration).
fn plain(clean: &[char], start: usize, end: usize) -> bool {
    let text = strip(slice(clean, start, end));
    !text.is_empty()
        && text.last() == Some(&';')
        && !text.iter().any(|c| "{}#".contains(*c))
        && re(NOT_PLAIN).match_at(text, 0).is_none()
}

/// `_body`: `Ok(None)` when a statement can't be delimited, `Err` where the Python raises.
fn body(clean: &[char], mut at: usize, stop: usize) -> Result<Option<Vec<(usize, usize)>>, ()> {
    let mut found = vec![];
    loop {
        let Some(hit) = solid(clean, at, stop) else { return Ok(Some(found)) };
        match statement_end(clean, hit, stop)? {
            Some(end) if end > hit => {
                found.push((hit, end));
                at = end;
            }
            _ => return Ok(None),
        }
    }
}

fn after(clean: &[char], at: usize, stop: usize) -> Result<Option<(usize, usize)>, ()> {
    let Some(hit) = solid(clean, at, stop) else { return Ok(None) };
    Ok(match statement_end(clean, hit, stop)? {
        Some(end) if end != 0 && plain(clean, hit, end) => Some((hit, end)),
        _ => None,
    })
}

fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    (lo..hi.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn before(clean: &[char], at: usize, floor: usize) -> Option<(usize, usize)> {
    let end = floor + rstrip(slice(clean, floor, at)).len();
    if end <= floor || clean[end - 1] != ';' {
        return None;
    }
    let mut start_after = floor as isize;
    for mark in [';', '{', '}'] {
        start_after = start_after.max(rfind_in(clean, mark, floor, end - 1) + 1);
    }
    let start = solid(clean, start_after as usize, end).unwrap_or(end);
    let text = slice(clean, start, end);
    if text.iter().filter(|&&c| c == '(').count() != text.iter().filter(|&&c| c == ')').count() || !plain(clean, start, end) {
        return None;
    }
    let head = rstrip(slice(clean, floor, start));
    match head.last() {
        None => Some((start, end)),
        Some(c) if ";{}".contains(*c) => Some((start, end)),
        _ => None,
    }
}

fn cat(parts: &[&[char]]) -> Text {
    parts.concat()
}

/// `variants(source, name)`; `Err` where the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let (mut out1, mut inn, mut out2): (Vec<(String, Text)>, Vec<(String, Text)>, Vec<(String, Text)>) = (vec![], vec![], vec![]);
    let latch_re = re(r"\s*while\s*\(\s*0\s*\)\s*;");
    for hit in finditer(&re(r"\bdo\s*\{"), clean, part.opening, part.end) {
        let (begin, opening) = (hit[0].unwrap(), hit[1].unwrap() - 1);
        let shut = close(clean, opening, '{', '}').filter(|&s| s != 0);
        let latch = shut.and_then(|s| latch_re.match_at(clean, s));
        let (Some(shut), Some(latch)) = (shut, latch) else { continue };
        let (last, stop) = (shut - 1, latch[1].unwrap());
        let Some(statements) = body(clean, opening + 1, last)? else { continue };
        if breaks_out(slice(clean, opening + 1, last))? {
            continue;
        }
        let src = |a: usize, b: usize| slice(source, a, b);
        let (head, tail) = (src(begin, opening + 1), src(last, stop));
        for count in [1usize, 2] {
            if statements.len() <= count {
                break;
            }
            let found = if count == 1 { &mut out1 } else { &mut out2 };
            if statements[statements.len() - count..].iter().all(|s| plain(clean, s.0, s.1)) {
                let cut = statements[statements.len() - count].0;
                let kept = rstrip(src(opening + 1, cut));
                let moved = rstrip(src(cut, last));
                found.push((FAMILY_OUT.to_string(), cat(&[src(0, begin), head, kept, &[' '], tail, &[' '], moved, src(stop, source.len())])));
            }
            if statements[..count].iter().all(|s| plain(clean, s.0, s.1)) {
                let cut = statements[count - 1].1;
                let moved = strip(src(opening + 1, cut));
                found.push((FAMILY_OUT.to_string(), cat(&[src(0, begin), moved, &[' '], head, src(cut, stop), src(stop, source.len())])));
            }
        }
        if let Some(following) = after(clean, stop, part.end - 1)? {
            if !statements.is_empty() {
                let taken = src(following.0, following.1);
                let body_text = rstrip(src(opening + 1, last));
                inn.push((FAMILY_IN.to_string(), cat(&[src(0, begin), head, body_text, &[' '], taken, &[' '], tail, src(following.1, source.len())])));
            }
        }
        if let Some(previous) = before(clean, begin, part.opening + 1) {
            if !statements.is_empty() {
                let taken = src(previous.0, previous.1);
                inn.push((FAMILY_IN.to_string(), cat(&[src(0, previous.0), head, &[' '], taken, src(opening + 1, stop), src(stop, source.len())])));
            }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out1.into_iter().chain(inn).chain(out2) {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen.truncate(LIMIT);
    Ok(seen)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "fence_edge_move.variants" => {
            let r = variants(&text(a[0]), &text(a[1])).ok()?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
