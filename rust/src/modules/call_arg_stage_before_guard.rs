//! call_arg_stage_before_guard.py: a call's address argument staged in a local before the `if` that sets its last argument.
//! Complete for every argument; a case where Python raises (`_declare` on a source it cannot read) is `None` (`ni`).
use super::integer_repair_support::{view, View};
use super::line_scan::{apply, block_end, lines, Line};
use super::pattern_repairs::{re, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, grp};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "call_arg_stage_before_guard";
const LIMIT: usize = 4;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect();
    words.join(&' ')
}

/// `_pointer_type(source, part, name)`: the declared type text of a pointer parameter or local called `name`, or `None`.
fn pointer_type(source: &[char], part: &View, name: &[char]) -> Option<Text> {
    let head = &source[..part.opening.min(source.len())];
    let from = if part.opening > 400 { part.opening - 400 } else { 0 };
    let declared = rx(&[&cs(r"([A-Za-z_][\w\s]*?\s*\*+)\s*"), &escape(name), &cs(r"\b\s*[,;)=]")], 0);
    let region = slice(source, from, part.end);
    let all = declared.find_all(region);
    if let Some(last) = all.last() {
        return Some(squeeze(&region[last[2].unwrap()..last[3].unwrap()]));
    }
    let nl = head.iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let tail = &head[nl..];
    let hit = rx(&[&cs(r"([A-Za-z_][\w\s]*?\s*\*+)\s*"), &escape(name), &cs(r"\b")], 0).search(tail, 0)?;
    Some(squeeze(&tail[hit[2].unwrap()..hit[3].unwrap()]))
}

/// `_declare(source, name, declaration)`; `None` where Python raises.
fn declare(source: &[char], name: &[char], declaration: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let first = source[part.opening..].iter().position(|&c| c == '\n')? + 1;
    let at = part.opening + first;
    let rest = slice_from(source, at);
    let n = rest.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    let indent: Text = if n == 0 { cs("    ") } else { rest[..n].to_vec() };
    Some(cat(&[&source[..at], &indent, declaration, &['\n'], &source[at..]]))
}

fn declaration(kind: &[char], local: &[char]) -> Text {
    if kind.last() == Some(&'*') { cat(&[kind, local, &[';']]) } else { cat(&[kind, &[' '], local, &[';']]) }
}

struct Staged {
    first: usize,
    last: usize,
    text: Text,
    kind: Text,
    local: Text,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body: Vec<Line> = lines(&part, source);
    let call_re = cs(r"([A-Za-z_]\w*)\s*\(\s*([A-Za-z_]\w*)\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)\s*([,)].*)\)\s*;");
    let assign = cs(r"[A-Za-z_]\w*\s*=(?!=)[^;]*;");
    let if_re = re(r"if\s*\(");
    let mut edits: Vec<Staged> = vec![];
    for (index, line) in body.iter().enumerate() {
        let Some(call) = fullmatch(&[&call_re], 0, line.stripped()) else { continue };
        if index < 4 {
            continue;
        }
        let close = index - 1;
        if body[close].stripped() != ['}'] {
            continue;
        }
        let low = (close as isize - 6).max(-1);
        let mut opening = None;
        let mut i = close as isize - 1;
        while i > low {
            let u = i as usize;
            if body[u].stripped() == ['{'] && block_end(&body, u) == Some(close) {
                opening = Some(u);
                break;
            }
            i -= 1;
        }
        let Some(opening) = opening else { continue };
        if opening < 1 || if_re.match_at(body[opening - 1].stripped(), 0).is_none() {
            continue;
        }
        let inside: Vec<&Line> = body[opening + 1..close].iter().filter(|l| !l.stripped().is_empty()).collect();
        if inside.len() != 1 || fullmatch(&[&assign], 0, inside[0].stripped()).is_none() {
            continue;
        }
        let (base, off) = (grp(line.stripped(), &call, 2).unwrap(), grp(line.stripped(), &call, 3).unwrap());
        let Some(kind) = pointer_type(source, &part, base) else { continue };
        let local = cat(&[base, &cs("_arg")]);
        if rx(&[&cs(r"\b"), &local, &cs(r"\b")], 0).search(&part.clean, 0).is_some() {
            continue;
        }
        let guard = &body[opening - 1];
        let stage = cat(&[guard.indent(), &local, &cs(" = "), base, &cs(" + "), off, &cs(";\n")]);
        let needle = cat(&[base, &cs(" + "), off]);
        let call_text = match line.source.windows(needle.len()).position(|w| w == &needle[..]) {
            Some(p) => cat(&[&line.source[..p], &local, &line.source[p + needle.len()..]]),
            None => line.source.clone(),
        };
        let mut block: Text = vec![];
        for item in &body[opening - 1..=close] {
            block.extend_from_slice(&item.source);
            block.push('\n');
        }
        edits.push(Staged { first: guard.start, last: line.end, text: cat(&[&stage, &block, &call_text, &['\n']]), kind, local });
    }
    let mut out: Vec<Text> = vec![];
    for e in edits.iter().take(LIMIT) {
        let child = apply(source, &[(e.first, e.last, e.text.clone())]);
        out.push(declare(&child, name, &declaration(&e.kind, &e.local))?);
    }
    if edits.len() > 1 {
        let all: Vec<Edit> = edits.iter().map(|e| (e.first, e.last, e.text.clone())).collect();
        let mut child = apply(source, &all);
        let mut seen: Vec<(&Text, &Text)> = vec![];
        for e in &edits {
            if !seen.contains(&(&e.kind, &e.local)) {
                seen.push((&e.kind, &e.local));
            }
        }
        for (kind, local) in seen {
            child = declare(&child, name, &declaration(kind, local))?;
        }
        out.push(child);
    }
    let mut unique: Vec<Text> = vec![];
    for c in out {
        if !unique.contains(&c) {
            unique.push(c);
        }
    }
    unique.truncate(LIMIT);
    Some(unique.into_iter().map(|c| (FAMILY.to_string(), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_arg_stage_before_guard.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
