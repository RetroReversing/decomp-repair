//! join_store_else_copy.py: the statement after an `if` whose arm calls, copied into that arm and into a new `else`.
//! `variants(source, name)` (the Python's `header` is unused): at most `LIMIT` children, one site each.
use super::csource::{find_char, rfind_char, sub};
use super::integer_repair_support::view;
use super::pattern_repairs::{close, close_paren, finditer, re, rstrip, slice, slice_from, span};
use crate::scan::py_isspace;

const FAMILY: &str = "join_store_else_copy";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn calls(text: &[char]) -> bool {
    let cast = re(r"\(\s*(?:(?:unsigned|signed|const|volatile|struct)\s+)*[A-Za-z_]\w*\s*\**\s*\)");
    let call = re(r"\b(?!(?:if|while|for|switch|return|sizeof)\b)[A-Za-z_]\w*\s*\(");
    call.search(&sub(&cast, text, &[' ']), 0).is_some()
}

/// `re.match(r'[ \t]*', text)[0]`.
fn indent_of(text: &[char]) -> Text {
    text.iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let if_re = re(r"\bif\s*\(");
    let arm_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b");
    let jump_re = re(r"\b(?:return|goto|break|continue)\b[^;]*;\s*$");
    let simple = re(r"[ \t]*[^;{}\n]*[^=!<>]=(?!=)[^;{}\n]*;[ \t]*\n");
    let stmt_kw = re(r"\s*(?:if|for|while|do|switch|return|case|default)\b");
    let mut out = vec![];
    for found in finditer(&if_re, slice(clean, lo, hi), 0, hi.saturating_sub(lo)) {
        let (fs, fe) = span(&found, 0);
        let start = lo + fs;
        let Some(cond_end) = close_paren(clean, lo + fe - 1) else { continue };
        let Some(arm) = arm_re.match_at(clean, cond_end) else { continue };
        let a = arm.get(1).copied().flatten().unwrap() - 1;
        let Some(b) = close(clean, a, '{', '}') else { continue };
        let body = slice(clean, a + 1, b - 1);
        if else_re.match_at(clean, b).is_some() || !calls(body) {
            continue;
        }
        if jump_re.search(body, 0).is_some() {
            continue;
        }
        let line_end = find_char(clean, '\n', b);
        if line_end < 0 || !slice(clean, b, line_end as usize).iter().all(|c| py_isspace(*c)) {
            continue;
        }
        let Some(stmt) = simple.match_at(clean, line_end as usize + 1) else { continue };
        let (ss, se) = span(&stmt, 0);
        let text = slice(clean, ss, se);
        if calls(text) || stmt_kw.match_at(text, 0).is_some() || text.contains(&':') {
            continue;
        }
        let semi = find_char(clean, ';', se);
        let follow = if semi < 0 { &clean[0..0] } else { slice(clean, se, semi as usize + 1) };
        if !calls(follow) {
            continue;
        }
        let line_of = |end: usize| (rfind_char(clean, '\n', end) + 1) as usize;
        let indent = indent_of(slice_from(clean, line_of(start)));
        let arm_line = line_of(b - 1);
        let arm_indent = indent_of(slice_from(clean, arm_line));
        let two = cs2(&arm_indent, &indent, clean[b - 1] == '}' && rfind_char(clean, '\n', b - 1) >= a as isize);
        let statement = super::csource::strip(slice(source, ss, se));
        let head = rstrip(slice(source, a, b - 1));
        let arm_text = join(&[head, &['\n'], &two, statement, &['\n'], slice(source, arm_line, b)]);
        let child = join(&[
            slice(source, 0, a),
            &arm_text,
            &['\n'],
            &arm_indent,
            &"else\n".chars().collect::<Vec<_>>(),
            &arm_indent,
            &"{\n".chars().collect::<Vec<_>>(),
            &two,
            statement,
            &['\n'],
            &arm_indent,
            &"}\n".chars().collect::<Vec<_>>(),
            slice_from(source, se),
        ]);
        out.push((FAMILY.to_string(), child));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

/// `inner`: `arm_indent + '  '` when the arm's closing brace is on a line of its own after the opening, else `indent + '  '`.
fn cs2(arm_indent: &[char], indent: &[char], own_line: bool) -> Text {
    let mut t = if own_line { arm_indent.to_vec() } else { indent.to_vec() };
    t.extend_from_slice(&[' ', ' ']);
    t
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "join_store_else_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
