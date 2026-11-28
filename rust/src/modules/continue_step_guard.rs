//! continue_step_guard.py: a loop's early `continue` that steps the counter first, written as a guard around the rest.
//!
//! `variants(source, name)` is total on valid `(str, str)` inputs and never returns `None`/`"ni"`.
use super::c_scan::{close as scan_close, own_loop_statements};
use super::csource::{blank, find, find_char, rfind_char, strip};
use super::pattern_repairs::{finditer, lstrip, re, re_m, rstrip, slice, slice_from};
use super::wave3_m_util::find_sub;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "continue_step_guard";
const LIMIT: usize = 4;

fn re_loop() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\b(for|while|do)\b"))
}

fn re_equality_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:^([^=!<>&|?;]+?)(==|!=)([^=!<>&|?;]+))\Z"))
}

fn re_not_a_step() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r#"["']|\b(?:if|else|for|while|do|switch|case|default|goto|break|continue|return)\b|[{}:?#]"#)
    })
}

fn re_simple_ident_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"(?:^!?\s*[A-Za-z_]\w*)\Z"))
}

fn bodies(clean: &[char], span: (usize, usize)) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for hit in finditer(re_loop(), clean, span.0, span.1) {
        let mut at = hit[1].unwrap();
        let kw = &clean[hit[2].unwrap()..hit[3].unwrap()];
        if kw != ['d', 'o'] {
            let paren = find_char(clean, '(', at);
            let end = if paren >= 0 {
                scan_close(clean, paren, &['('], &[')']).unwrap_or(-1)
            } else {
                -1
            };
            if end < 0 {
                continue;
            }
            at = (end + 1) as usize;
        }
        while at < span.1 && py_isspace(clean[at]) {
            at += 1;
        }
        if slice(clean, at, at + 1) != ['{'] {
            continue;
        }
        let end = scan_close(clean, at as isize, &['{'], &['}']).unwrap_or(-1);
        if end >= 0 {
            out.push((at, end as usize));
        }
    }
    out
}

fn count_char(t: &[char], ch: char) -> usize {
    t.iter().filter(|&&c| c == ch).count()
}

fn negated(condition: &[char]) -> Text {
    let text = strip(condition);
    if text.first() == Some(&'!') && lstrip(&text[1..]).first() == Some(&'(') {
        let inner = lstrip(&text[1..]);
        if scan_close(inner, 0, &['('], &[')']) == Some((inner.len() - 1) as isize) {
            return strip(&inner[1..inner.len() - 1]).to_vec();
        }
    }
    if let Some(hit) = re_equality_full().match_at(text, 0) {
        let lhs = &text[hit[2].unwrap()..hit[3].unwrap()];
        let op = &text[hit[4].unwrap()..hit[5].unwrap()];
        let rhs = &text[hit[6].unwrap()..hit[7].unwrap()];
        if count_char(lhs, '(') == count_char(lhs, ')')
            && count_char(rhs, '(') == count_char(rhs, ')')
        {
            let mut out = strip(lhs).to_vec();
            out.extend_from_slice(&cs(if op == ['=', '='] { " != " } else { " == " }));
            out.extend_from_slice(strip(rhs));
            return out;
        }
    }
    if re_simple_ident_full().match_at(text, 0).is_some() {
        if text.first() == Some(&'!') {
            return strip(&text[1..]).to_vec();
        }
        let mut out = vec!['!'];
        out.extend_from_slice(text);
        return out;
    }
    let mut out = cs("!(");
    out.extend_from_slice(text);
    out.push(')');
    out
}

fn declares(rest: &[char], step: &[char]) -> bool {
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for m in re(r"[A-Za-z_]\w*").find_all(step) {
        names.insert(step[m[0].unwrap()..m[1].unwrap()].to_vec());
    }
    for name in names {
        let decl_re = rx(
            &[
                &cs(r"(?:^|[;{}])\s*[A-Za-z_]\w*[\s*]+(?:[^;{}()]*,[\s*]*)?"),
                &escape(&name),
                &cs(r"\b\s*[=;,\[)]"),
            ],
            0,
        );
        if decl_re.search(rest, 0).is_some() {
            return true;
        }
    }
    false
}

fn trim_newlines(mut t: &[char]) -> &[char] {
    while t.first() == Some(&'\n') {
        t = &t[1..];
    }
    while t.last() == Some(&'\n') {
        t = &t[..t.len() - 1];
    }
    t
}

fn guard(source: &[char], clean: &[char], opening: usize, closing: usize) -> Vec<Text> {
    let mut out = vec![];
    let Some(continues) =
        own_loop_statements(clean, (opening + 1) as isize, closing as isize, &cs("continue"))
    else {
        return out;
    };
    let if_re = re(r"\bif\s*\(");
    let arm_re = re(r"\s*(\{)?\s*");
    let else_re = re(r"\s*else\b");
    let word_re = re(r"\w+|\+\+|--|[^\w\s]");
    let indent_re = re(r"[ \t]*");

    for at in continues {
        let skips = if_re.find_all(slice(clean, opening + 1, at));
        let Some(last_skip) = skips.last() else {
            continue;
        };
        let start = opening + 1 + last_skip[0].unwrap();
        let paren = opening + 1 + last_skip[1].unwrap() - 1;
        let paren_end = scan_close(clean, paren as isize, &['('], &[')']).unwrap_or(-1);
        if paren_end < 0 || (paren_end as usize) >= at {
            continue;
        }
        let paren_end = paren_end as usize;
        let before = rstrip(slice(clean, opening, start));
        if !matches!(before.last(), Some(';' | '{' | '}')) {
            continue;
        }
        let between_open_start = slice(clean, opening + 1, start);
        if count_char(between_open_start, '{') != count_char(between_open_start, '}') {
            continue;
        }
        let arm = arm_re.match_at(clean, paren_end + 1).unwrap();
        let arm_brace = arm[2].is_some();
        let arm_end = arm[1].unwrap();
        let step = strip(slice(clean, arm_end, at));
        if !step.is_empty()
            && (!arm_brace || !step.ends_with(&[';']) || re_not_a_step().search(step, 0).is_some())
        {
            continue;
        }
        let src_step = slice(source, arm_end, at);
        if src_step.contains(&'"') || src_step.contains(&'\'') {
            continue;
        }
        let tail_re = if arm_brace {
            re(r"continue\s*;\s*\}")
        } else {
            re(r"continue\s*;\s*")
        };
        let Some(tail) = tail_re.match_at(clean, at) else {
            continue;
        };
        let tail_end = tail[1].unwrap();
        if else_re.match_at(slice(clean, tail_end, closing), 0).is_some() {
            continue;
        }
        let body = rstrip(slice(clean, tail_end, closing));
        let mut step_start = body.len();
        if !step.is_empty() {
            let words: Vec<Text> = word_re
                .find_all(step)
                .iter()
                .map(|m| escape(&step[m[0].unwrap()..m[1].unwrap()]))
                .collect();
            let mut pat = Text::new();
            for (i, w) in words.iter().enumerate() {
                if i > 0 {
                    pat.extend_from_slice(&cs(r"\s*"));
                }
                pat.extend_from_slice(w);
            }
            pat.push('$');
            let Some(last_m) = rx(&[&pat], 0).search(body, 0) else {
                continue;
            };
            let ls = last_m[0].unwrap();
            let src_tail = slice(source, tail_end + ls, closing);
            if src_tail.contains(&'"') || src_tail.contains(&'\'') {
                continue;
            }
            step_start = ls;
        }
        let rest = rstrip(&body[..step_start]);
        if rest.is_empty()
            || !matches!(rest.last(), Some(';' | '}'))
            || count_char(rest, '{') != count_char(rest, '}')
            || declares(rest, step)
        {
            continue;
        }
        let rest_end = tail_end + rest.len();
        let line_start = (rfind_char(source, '\n', start) + 1) as usize;
        let indent = match indent_re.match_at(&source[line_start..start], 0) {
            Some(m) => &source[line_start + m[0].unwrap()..line_start + m[1].unwrap()],
            None => &[],
        };
        let inner_trimmed = rstrip(trim_newlines(slice(source, tail_end, rest_end)));
        let mut inner = Text::new();
        for (i, line) in inner_trimmed.split(|&c| c == '\n').enumerate() {
            if i > 0 {
                inner.push('\n');
            }
            if !strip(line).is_empty() {
                inner.extend_from_slice(&cs("    "));
            }
            inner.extend_from_slice(line);
        }
        let cond = negated(slice(source, paren + 1, paren_end));
        let mut child = source[..start].to_vec();
        child.extend_from_slice(&cs("if ("));
        child.extend_from_slice(&cond);
        child.extend_from_slice(&cs(") {\n"));
        child.extend_from_slice(&inner);
        child.push('\n');
        child.extend_from_slice(indent);
        child.push('}');
        child.extend_from_slice(slice_from(source, rest_end));
        out.push(child);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else {
        return vec![];
    };
    if find_sub(&source[span.0..span.1], &cs("continue"), 0).is_none() {
        return vec![];
    }
    let clean = blank(source);
    if re_m(r"^[ \t]*#|\b(?:asm|__asm__)\b")
        .search(&clean[span.0..span.1], 0)
        .is_some()
    {
        return vec![];
    }
    let mut out = vec![];
    for (opening, closing) in bodies(&clean, span) {
        out.extend(guard(source, &clean, opening, closing));
    }
    let mut deduped: Vec<(String, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    for text in out {
        if seen.insert(text.clone()) {
            deduped.push((FAMILY.to_string(), text));
            if deduped.len() >= LIMIT {
                break;
            }
        }
    }
    deduped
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
    s.split('.')
        .all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "continue_step_guard.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let res = variants(&text(a[0]), &text(a[1]));
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
