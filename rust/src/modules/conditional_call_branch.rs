//! conditional_call_branch.py: move a shared call into both arms of an adjacent conditional assignment.
//! Returns `None`/`"ni"` when Python raises (`TypeError` on `header=None` when the function is found,
//! or `brace_pairs` outer `None`).
use super::arm_block_support::{brace_pairs, statements};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, group, re, re_m};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
const FAMILY: &str = "conditional_call_branch";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn re_select() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"if\s*\(\s*(?P<cond>{IDENT})\s*\)\s*(?P<assign>{IDENT}\s*=\s*{NUMBER}\s*;)\s*\Z"
        ))
    })
}

fn re_call() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"{IDENT}\s*\(")))
}

fn re_do() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"do\s*\{"))
}

fn re_while_zero() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*while\s*\(\s*0[uUlL]*\s*\)\s*;\s*\Z"))
}

fn re_semi_full() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;\s*\Z"))
}

fn re_semi_head() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(r"\s*;"))
}

fn re_ident() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(IDENT))
}

fn call_span(clean: &[char], start: usize, end: usize, depth: usize) -> Option<(usize, usize)> {
    if depth > 12 {
        return None;
    }
    let end = end.min(clean.len());
    if start > end {
        return None;
    }
    let mut at = start;
    while at < end && py_isspace(clean[at]) {
        at += 1;
    }
    let window = &clean[..end];
    if let Some(wrapper) = re_do().match_at(window, at) {
        let opening = wrapper[1].unwrap() - 1;
        let closing = close(clean, opening, '{', '}')?;
        if closing == 0 || closing > end || re_while_zero().match_at(&clean[closing..end], 0).is_none() {
            return None;
        }
        return call_span(clean, opening + 1, closing - 1, depth + 1);
    }
    let call = re_call().match_at(window, at)?;
    let call_end = call[1].unwrap();
    let callee = match clean[at..call_end].iter().position(|&c| c == '(') {
        Some(pos) => strip(&clean[at..at + pos]),
        None => strip(&clean[at..call_end]),
    };
    let callee_str: String = callee.iter().collect();
    if matches!(callee_str.as_str(), "if" | "while" | "for" | "switch" | "sizeof") {
        return None;
    }
    let closing = close(clean, call_end - 1, '(', ')')?;
    if closing == 0 || closing > end || re_semi_full().match_at(&clean[closing..end], 0).is_none() {
        return None;
    }
    let semi = re_semi_head().match_at(&clean[closing..end], 0)?;
    Some((at, closing + (semi[1].unwrap() - semi[0].unwrap())))
}

fn integer_condition(text: &[char], name: &[char]) -> bool {
    let name_esc: String = escape(name).iter().collect();
    let decl_re = re(&format!(r"\b({IDENT})\s+{name_esc}\s*(?=[,;=)])"));
    let mut kinds: Vec<Text> = vec![];
    for m in decl_re.find_all(text) {
        let k = group(text, &m, 1);
        let k_str: String = k.iter().collect();
        if !matches!(
            k_str.as_str(),
            "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "int" | "short" | "char"
        ) {
            return false;
        }
        if !kinds.iter().any(|x| x.as_slice() == k) {
            kinds.push(k.to_vec());
        }
    }
    if kinds.is_empty() {
        return false;
    }
    if re(&format!(r"\b{IDENT}\s*\*+\s*{name_esc}\b")).search(text, 0).is_some() {
        return false;
    }
    for kind in kinds {
        let k_str: String = kind.iter().collect();
        if matches!(k_str.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32") {
            let k_esc: String = escape(&kind).iter().collect();
            if re(&format!(
                r"\btypedef\s+(?:signed|unsigned)\s+(?:char|short|int)\s+{k_esc}\s*;"
            ))
            .search(text, 0)
            .is_none()
            {
                return false;
            }
        }
    }
    true
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    variants_inner(source, name, Some(header))
}

fn variants_inner(source: &[char], name: &[char], header: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let header = header?;
    let mut combined = Vec::with_capacity(header.len() + 1 + source.len());
    combined.extend_from_slice(header);
    combined.push('\n');
    combined.extend_from_slice(source);
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&combined, 0).is_some() {
        return Some(vec![]);
    }
    if re_m(r"^\s*#|\b(?:asm|__asm__|setjmp|longjmp)\b")
        .search(&clean[span.0..span.1], 0)
        .is_some()
    {
        return Some(vec![]);
    }
    let pairs_opt = brace_pairs(&clean, span.0 as isize, span.1 as isize)?;
    let Some(pairs) = pairs_opt else { return Some(vec![]) };
    if pairs.is_empty() {
        return Some(vec![]);
    }
    let declarations = blank(&combined);
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"))
        .find_all(&declarations)
        .into_iter()
        .map(|m| group(&declarations, &m, 1).to_vec())
        .collect();
    let comment_re = re(r"/\*|//");
    let indent_re = re(r"[ \t]*$");
    let mut out = vec![];
    for (opening, closing) in pairs {
        let siblings = statements(&clean, (opening + 1) as isize, closing as isize)?;
        for pair in siblings.windows(2) {
            let (a, b) = pair[0];
            let (c, d) = pair[1];
            let Some(selected) = re_select().match_at(&clean[a..b], 0) else { continue };
            let Some(call) = call_span(&clean, c, d, 0) else { continue };
            if !strip(&source[b..c]).is_empty() || comment_re.search(&source[a..d], 0).is_some() {
                continue;
            }
            let call_text: String = source[call.0..call.1].iter().collect();
            let mut stmt_plus_call = Vec::with_capacity((b - a) + (call.1 - call.0));
            stmt_plus_call.extend_from_slice(&clean[a..b]);
            stmt_plus_call.extend_from_slice(&clean[call.0..call.1]);
            if re_ident()
                .find_all(&stmt_plus_call)
                .into_iter()
                .any(|m| macros.contains(group(&stmt_plus_call, &m, 0)))
            {
                continue;
            }
            let condition = group(&clean[a..b], &selected, 1);
            if !integer_condition(&declarations, condition) {
                continue;
            }
            let cond_str: String = condition.iter().collect();
            let assign_str: String = source[a + selected[4].unwrap()..a + selected[5].unwrap()].iter().collect();
            let indent_m = indent_re.search(&source[..a], 0).unwrap();
            let indent: String = source[indent_m[0].unwrap()..indent_m[1].unwrap()].iter().collect();
            let replacement = format!(
                "if ({cond_str} == 0) {{\n{indent}    {call_text}\n{indent}}} else {{\n{indent}    {assign_str}\n{indent}    {call_text}\n{indent}}}"
            );
            let mut text = Vec::with_capacity(source.len() + replacement.len());
            text.extend_from_slice(&source[..a]);
            text.extend(replacement.chars());
            text.extend_from_slice(&source[d..]);
            out.push((cs(FAMILY), text));
        }
    }
    Some(out)
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "conditional_call_branch.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = if a.len() <= 2 {
                Some(vec![])
            } else if a[2] == "none" || (ffi && !a[2].starts_with("u:")) {
                None
            } else {
                Some(text(a[2]))
            };
            Some(
                variants_inner(&text(a[0]), &text(a[1]), header.as_deref())
                    .map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(f), s(t)]))),
            )
        }
        _ => None,
    }
}
