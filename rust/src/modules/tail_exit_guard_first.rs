//! tail_exit_guard_first.py: a closing failure tail written as the guard in front of the function's work. Complete.
//! `variants` answers `None` (dispatch `ni`) only when the clean text has no `}` before the function's end.
use super::early_return_guard_block::negate;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, re, slice};
use super::wave3_m_util::strip;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "tail_exit_guard_first";

/// `guard_shape_repairs._guards`: each top-level `if (cond) {` as (start, condition, block start, block end).
pub fn guards(part: &View) -> Vec<(usize, Text, usize, usize)> {
    let (clean, base) = (&part.clean, part.opening + 1);
    let mut out = vec![];
    for hit in re(r"\bif\s*\(").find_all(slice(clean, base, part.end)) {
        let start = base + hit[0].unwrap();
        let before = slice(clean, base, start);
        if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let Some(end) = close(clean, base + hit[1].unwrap() - 1, '(', ')').filter(|&e| e != 0) else { continue };
        let Some(block) = re(r"\s*\{").match_at(&clean[end..], 0) else { continue };
        let opening = end + block[1].unwrap() - 1;
        if let Some(after) = close(clean, opening, '{', '}').filter(|&a| a != 0) {
            out.push((start, slice(&part.source, base + hit[1].unwrap(), end - 1).to_vec(), opening, after));
        }
    }
    out
}

fn lines_join(text: &[char], f: impl Fn(&[char]) -> Option<Text>) -> Text {
    let mut out: Vec<Text> = vec![];
    for row in text.split(|&c| c == '\n') {
        if let Some(t) = f(row) {
            out.push(t);
        }
    }
    out.join(&'\n')
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let stop = clean[..part.end.min(clean.len())].iter().rposition(|&c| c == '}')?;
    let exit = re(r"\breturn\b(?P<value>[^;{}]*);\s*$");
    let declaration = re(&format!(r"(?:^|[;{{}}])\s*(?!return\b|if\b|else\b|goto\b)(?:{IDENT}\s+)+(?:\*\s*)*{IDENT}\s*(?:[=;,\[])"));
    let jumps = re(&format!(r"\bgoto\b|(?:^|[;{{}}])\s*(?!case\b|default\b){IDENT}\s*:(?!:)"));
    let else_ = re(r"\s*else\b");
    let mut result = vec![];
    for (start, condition, opening, after) in guards(&part) {
        if after > stop {
            continue; // Python's clean[after:stop] is empty: no failure tail to move
        }
        let (work, fail) = (slice(clean, opening + 1, after - 1), slice(clean, after, stop));
        let both: Text = [work, fail].concat();
        if else_.match_at(fail, 0).is_some() || fail.contains(&'{') || fail.contains(&'}') || jumps.search(&both, 0).is_some() {
            continue;
        }
        let (Some(leaves), Some(closes)) = (exit.search(work, 0), exit.search(fail, 0)) else { continue };
        if strip(&fail[..closes[0].unwrap()]).is_empty() || declaration.search(fail, 0).is_some() {
            continue;
        }
        let w = &work[..leaves[0].unwrap()];
        if w.iter().filter(|&&c| c == '{').count() != w.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..start].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut inner = indent.clone();
        inner.extend(cs("    "));
        let moved = lines_join(slice(source, after, stop), |row| {
            let r = strip(row);
            if r.is_empty() { None } else { let mut t = inner.clone(); t.extend_from_slice(r); Some(t) }
        });
        let raw = slice(source, opening + 1, after - 1);
        let lo = raw.iter().position(|&c| c != '\n').unwrap_or(raw.len());
        let hi = raw.iter().rposition(|&c| c != '\n').map_or(lo, |p| p + 1).max(lo);
        let mut body: Text = raw[lo..hi].to_vec();
        while body.last().is_some_and(|&c| py_isspace(c)) {
            body.pop();
        }
        if declaration.search(work, 0).is_some() {
            let mut t = indent.clone();
            t.extend(cs("{\n"));
            t.extend_from_slice(&body);
            t.push('\n');
            t.extend_from_slice(&indent);
            t.push('}');
            body = t;
        } else {
            body = lines_join(&body, |row| if row.starts_with(&inner) && row.len() >= 4 { Some(row[4..].to_vec()) } else { Some(row.to_vec()) });
        }
        let mut text = cs("if (");
        text.extend(negate(&condition));
        text.extend(cs(") {\n"));
        text.extend_from_slice(&moved);
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend(cs("}\n"));
        text.extend_from_slice(&body);
        text.push('\n');
        result.push((FAMILY.to_string(), edit(source, &[(start, stop, text)])));
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tail_exit_guard_first.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
