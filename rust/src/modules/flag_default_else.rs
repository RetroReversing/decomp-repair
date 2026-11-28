//! flag_default_else.py: a flag cleared before a guarded block that sets it last, written as the guard's `else` arm.
//! Texts are `&[char]`, every index a code-point offset. Outer `None` of `variants`: the function span has no `{`
//! (Python then slices from -1; keep the Python).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, span};
use super::cs;

const FAMILY: &str = "flag_default_else";
const LIMIT: usize = 8;
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

type Text = Vec<char>;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span_) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let cleared = re_m(&format!(r"^([ \t]*)([A-Za-z_]\w*) = ({LITERAL});\n[ \t]*if \("));
    let mut result = vec![];
    for found in finditer(&cleared, &clean, opening, span_.1) {
        let flag: String = group(&clean, &found, 2).iter().collect();
        let declared = re_m(&format!(r"^[ \t]*(?:unsigned |signed )?[A-Za-z_]\w*[ \t]+{flag};")).search(slice(&clean, opening, span_.1), 0);
        let (fs, fe) = span(&found, 0);
        let paren = fe - 1;
        let Some(end_condition) = close(&clean, paren, '(', ')') else { continue };
        let word = re(&format!(r"\b{flag}\b"));
        if declared.is_none() || word.search(slice(&clean, paren, end_condition), 0).is_some() { continue; }
        let Some(brace) = (end_condition..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(&clean, end_condition, brace)).is_empty() { continue; }
        let Some(end) = close(&clean, brace, '{', '}') else { continue };
        if re(r"\s*else\b").match_at(slice(&clean, end, clean.len()), 0).is_some() { continue; }
        let body = slice(&clean, brace + 1, end.saturating_sub(1));
        let Some(last) = re(&format!(r"(?<![\w.>]){flag} = {LITERAL};\s*\Z")).search(body, 0) else { continue };
        if word.find_all(body).len() != 1 { continue; }
        let before = rstrip(slice(body, 0, last[0].unwrap()));
        let opens = before.iter().filter(|&&c| c == '{').count();
        let closes = before.iter().filter(|&&c| c == '}').count();
        if opens != closes || (!before.is_empty() && !matches!(before.last(), Some(';') | Some('}'))) { continue; }
        let indent = group(&clean, &found, 1);
        let (ks, ke) = span(&found, 3);
        let mut text = source[..fs].to_vec();
        text.extend_from_slice(indent);
        text.extend_from_slice(slice(source, fe - 4, end));
        text.extend(cs(" else {\n"));
        text.extend_from_slice(indent);
        text.extend(cs("    "));
        text.extend(cs(&flag));
        text.extend(cs(" = "));
        text.extend_from_slice(slice(source, ks, ke));
        text.extend(cs(";\n"));
        text.extend_from_slice(indent);
        text.push('}');
        text.extend_from_slice(slice(source, end, source.len()));
        result.push((FAMILY.to_string(), text));
        if result.len() >= LIMIT { break; }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flag_default_else.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}
