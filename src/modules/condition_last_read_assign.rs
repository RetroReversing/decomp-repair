//! condition_last_read_assign.py: move a field read at the top of an `if` body into the condition's last `&&`
//! operand as an assignment when the local is unused afterward and unread later in that operand.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{close, finditer, lstrip, re, slice, slice_from};
use super::wave10_p_util::gn;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "condition_last_read_assign";
const LIMIT: usize = 6;

fn re_if() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\bif\s*\("))
}

fn re_first() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"\s*(?P<local>{IDENT})\s*=\s*(?P<read>{IDENT}(?:\s*(?:->|\.)\s*{IDENT})+)\s*;[ \t]*\n?"
        ))
    })
}

fn re_lead() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"[\s(]*"))
}

fn re_trail() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*(?:->|\.|\[|\w)"))
}

fn last_operand(condition: &[char]) -> Option<usize> {
    let (mut depth, mut start, mut at) = (0i64, 0usize, 0usize);
    while at < condition.len() {
        let ch = condition[at];
        depth += matches!(ch, '(' | '[') as i64 - matches!(ch, ')' | ']') as i64;
        if depth == 0 && (condition[at..].starts_with(&['|', '|']) || ch == '?' || ch == ',') {
            return None;
        }
        if depth == 0 && condition[at..].starts_with(&['&', '&']) {
            start = at + 2;
            at += 1;
        }
        at += 1;
    }
    Some(start)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body_span = slice(clean, part.opening, part.end);
    let mut found = vec![];
    for m in finditer(re_if(), clean, part.opening, part.end) {
        let m_end = m[1].unwrap();
        let Some(stop) = close(clean, m_end - 1, '(', ')') else { continue };
        if stop == 0 {
            continue;
        }
        let after_stop = slice(clean, stop, part.end);
        let opening = stop + after_stop.len() - lstrip(after_stop).len();
        if clean.get(opening) != Some(&'{') {
            continue;
        }
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        if end == 0 {
            continue;
        }
        let Some(first) = re_first().match_at(clean, opening + 1) else { continue };
        let local = gn(clean, &first, re_first(), "local");
        let read = gn(clean, &first, re_first(), "read");
        let condition = slice(clean, m_end, stop - 1);
        let Some(start) = last_operand(condition) else { continue };
        let lead = re_lead().match_at(condition, start).unwrap()[1].unwrap();
        if !slice_from(condition, lead).starts_with(&read)
            || re_trail().match_at(slice_from(condition, lead + read.len()), 0).is_some()
        {
            continue;
        }
        let esc_local = escape(&local);
        let local_use = rx(&[&cs(r"(?<![\w.>])"), &esc_local, &cs(r"\b")], 0);
        if local_use.search(slice_from(condition, lead), 0).is_some() {
            continue;
        }
        let declared = rx(
            &[
                &cs(r"(?:^|(?<=[;{}]))\s*(?:"),
                &cs(IDENT),
                &cs(r"\s+|\*\s*)+\*?\s*"),
                &esc_local,
                &cs(r"\s*(?:,[^;()]*)?;|\b"),
                &cs(IDENT),
                &cs(r"\s+(?:"),
                &cs(IDENT),
                &cs(r"\s*,\s*)+"),
                &esc_local,
                &cs(r"\b[^;()]*;"),
            ],
            0,
        );
        let addr_re = rx(&[&cs(r"(?&)\s*"), &esc_local, &cs(r"\b")], 0);
        if declared.search(body_span, 0).is_none() || addr_re.search(body_span, 0).is_some() {
            continue;
        }
        if local_use.search(slice(clean, end, part.end), 0).is_some() {
            continue;
        }
        let at = m_end + lead;
        let first_end = first[1].unwrap();
        let mut text = Text::new();
        text.extend_from_slice(&source[..at]);
        text.push('(');
        text.extend_from_slice(&local);
        text.extend_from_slice(&cs(" = "));
        text.extend_from_slice(&source[at..at + read.len()]);
        text.push(')');
        text.extend_from_slice(&source[at + read.len()..opening + 1]);
        text.push('\n');
        text.extend_from_slice(&source[first_end..]);
        found.push((FAMILY.to_string(), text));
        if found.len() >= LIMIT {
            break;
        }
    }
    found
}

fn is_valid_wire_str(s: &str) -> bool {
    if super::fmt::s(&[]) == "u:" {
        return s.starts_with("u:");
    }
    if s == "-" || s.starts_with("u:") {
        return true;
    }
    if s == "none" || s.starts_with('[') || s.starts_with('(') {
        return false;
    }
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_last_read_assign.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
