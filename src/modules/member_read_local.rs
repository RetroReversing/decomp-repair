//! member_read_local.py: a stack record's member read through its name many times in one `if`, read from a local copy.
//! Complete for every argument; a case where Python raises (`_declare` on a source it cannot read) is `None` (`ni`).
use super::integer_repair_support::view;
use super::line_scan::{apply, block_end, lines};
use super::pattern_repairs::{finditer, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, sub};
use super::{cs, escape, rx};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "member_read_local";
const LIMIT: usize = 4;
const MINIMUM: usize = 3;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `' '.join(text.split())`.
fn squeeze(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).collect();
    words.join(&' ')
}

/// `_members(source, clean, part)`: `[((record, member), type)]` for the struct locals declared in the body, in insertion order.
fn members(part: &super::integer_repair_support::View) -> Vec<((Text, Text), Text)> {
    let region = slice(&part.clean, part.opening, part.end);
    let record_re = re(r"\b(?:struct|union)\b[^{};]*\{([^{}]*)\}\s*([A-Za-z_]\w*)\s*;");
    let mut found: Vec<((Text, Text), Text)> = vec![];
    for record in record_re.find_all(region) {
        let body = &region[record[2].unwrap()..record[3].unwrap()];
        let rname = region[record[4].unwrap()..record[5].unwrap()].to_vec();
        for piece in body.split(|&c| c == ';') {
            let Some(m) = fullmatch(&[&cs(r"\s*([A-Za-z_][\w\s\*]*?)\s*([A-Za-z_]\w*)\s*")], 0, piece) else { continue };
            let (ty, mname) = (grp(piece, &m, 1).unwrap(), grp(piece, &m, 2).unwrap().to_vec());
            let squeezed = squeeze(ty);
            let spaced = sub(&re(r"\s*\*"), &cs(" *"), &squeezed, 0);
            let kind = replace_all(&spaced, &cs("* *"), &cs("**"));
            let key = (rname.clone(), mname);
            match found.iter_mut().find(|(k, _)| *k == key) {
                Some((_, v)) => *v = kind,
                None => found.push((key, kind)),
            }
        }
    }
    found
}

/// `text.replace(old, new)`.
fn replace_all(t: &[char], old: &[char], new: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i..].starts_with(old) {
            out.extend_from_slice(new);
            i += old.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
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

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let body = lines(&part, source);
    let found = members(&part);
    let if_re = re(r"if\s*\(");
    let mut out: Vec<Text> = vec![];
    for (index, line) in body.iter().enumerate() {
        if if_re.match_at(line.stripped(), 0).is_none() {
            continue;
        }
        let nxt = index + 1;
        let closing = if nxt < body.len() && body[nxt].stripped() == ['{'] { block_end(&body, nxt) } else { None };
        let Some(closing) = closing else { continue };
        let span: Text = body[index..=closing].iter().map(|i| i.text.clone()).collect::<Vec<_>>().join(&'\n');
        for ((record, member), kind) in &found {
            let access = cat(&[&cs(r"(?<![\w.>&])"), &escape(record), &cs(r"\."), &escape(member), &cs(r"\b(?!\s*(?:\[|\.))")]);
            let reads = rx(&[&access], 0).find_all(&span).len();
            let addr = rx(&[&cs(r"(?&)\s*"), &escape(record), &cs(r"\."), &escape(member), &cs(r"\b")], 0);
            let assigned = rx(&[&access, &cs(r"\s*(?:[-+*/&|^]|<<|>>)?=(?!=)")], 0);
            if reads < MINIMUM || addr.search(&span, 0).is_some() || assigned.search(&span, 0).is_some() {
                continue;
            }
            let copy = cat(&[member, &cs("_copy")]);
            if rx(&[&cs(r"\b"), &escape(&copy), &cs(r"\b")], 0).search(&part.clean, 0).is_some() {
                continue;
            }
            let (at, end) = (body[index].start, body[closing].end);
            let text_in = sub(&rx(&[&access], 0), &copy, slice(source, at, end), 0);
            let indent = body[index].indent();
            let replacement = cat(&[indent, &copy, &cs(" = "), record, &['.'], member, &cs(";\n"), &text_in]);
            let child = apply(source, &[(at, end, replacement)]);
            let decl = if kind.last() == Some(&'*') { cat(&[kind, &copy, &[';']]) } else { cat(&[kind, &[' '], &copy, &[';']]) };
            let child = declare(&child, name, &decl)?;
            out.push(child);
        }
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
        "member_read_local.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
