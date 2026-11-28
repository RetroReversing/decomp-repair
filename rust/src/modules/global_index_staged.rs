//! global_index_staged.py: read a global index into a local before the global pointer it indexes.
use super::csource::{code_only, find, rfind_char, sub};
use super::pattern_repairs::{contains, group, lstrip, re, re_m, rstrip, slice};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "global_index_staged";
const MAX_CHILDREN: usize = 6;
const INTEGER: &str = r"(?:s8|u8|s16|u16|s32|u32|(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|unsigned|size_t)";

fn starts_any(t: &[char], prefixes: &[&str]) -> bool {
    prefixes.iter().any(|p| {
        let pc = cs(p);
        t.len() >= pc.len() && t[..pc.len()] == pc[..]
    })
}

fn ends_any(t: &[char], suffixes: &[&str]) -> bool {
    suffixes.iter().any(|p| {
        let pc = cs(p);
        t.len() >= pc.len() && t[t.len() - pc.len()..] == pc[..]
    })
}

fn sites(statement: &[char], pointers: &BTreeSet<Text>, indexes: &[(Text, Text)]) -> Vec<(usize, usize, usize)> {
    let assign_re = re(r"(?:[-+*/%&|^]|<<|>>)?=(?!=)");
    let subscript_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\[$");
    let left_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\+$");
    let right_re = re(r"\+\s*([A-Za-z_]\w*)(?![\w\[.(]|\s*->)");
    let mut found = vec![];
    for (idx_pos, (name, _)) in indexes.iter().enumerate() {
        let n: String = escape(name).iter().collect();
        let uses = re(&format!(r"(?<![\w.>]){n}(?!\w)")).find_all(statement);
        if uses.len() != 1 {
            continue;
        }
        let start = uses[0][0].unwrap();
        let end = uses[0][1].unwrap();
        let before = rstrip(&statement[..start]);
        let after = lstrip(&statement[end..]);
        if starts_any(after, &["++", "--", "[", ".", "->", "("])
            || ends_any(before, &["++", "--", "&"])
            || assign_re.match_at(after, 0).is_some()
        {
            continue;
        }
        let sub_hit = subscript_re.search(before, 0);
        let left_hit = left_re.search(before, 0);
        let right_hit = right_re.match_at(after, 0);
        let is_sub = sub_hit.as_ref().is_some_and(|m| pointers.contains(group(before, m, 1)))
            && after.first() == Some(&']');
        let is_left = left_hit.as_ref().is_some_and(|m| pointers.contains(group(before, m, 1)))
            && !after.first().is_some_and(|c| "*/[.".contains(*c));
        let is_right = right_hit.as_ref().is_some_and(|m| pointers.contains(group(after, m, 1)))
            && !before.last().is_some_and(|c| "*/-".contains(*c));
        if is_sub || is_left || is_right {
            found.push((start, end, idx_pos));
        }
    }
    found
}

fn normalize_ws(t: &[char]) -> Text {
    let mut out = vec![];
    let mut in_ws = true;
    for &c in t {
        if py_isspace(c) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    if out.last() == Some(&' ') {
        out.pop();
    }
    out
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    variants_inner(source, name, Some(header)).unwrap_or_default()
}

fn variants_inner(source: &[char], name: &[char], header: Option<&[char]>) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = code_only(source);
    let Some(op) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{') else {
        return Some(vec![]);
    };
    let opening = span.0 + op;
    let header = header?;
    let mut outside = code_only(header);
    outside.push('\n');
    outside.extend_from_slice(slice(&clean, 0, span.0));
    outside.extend_from_slice(&clean[span.1.min(clean.len())..]);

    let index_global = re_m(&format!(r"^[ \t]*extern\s+({INTEGER})\s+([A-Za-z_]\w*)\s*;"));
    let pointer_global = re_m(r"^[ \t]*extern\s+(?:(?:struct|union|unsigned|signed)\s+)?[A-Za-z_]\w*\s*\*+\s*([A-Za-z_]\w*)\s*;");
    let pointers: BTreeSet<Text> = pointer_global
        .find_all(&outside)
        .into_iter()
        .map(|m| group(&outside, &m, 1).to_vec())
        .collect();

    let mut indexes: Vec<(Text, Text)> = vec![];
    for m in index_global.find_all(&outside) {
        let kind = normalize_ws(group(&outside, &m, 1));
        let g = group(&outside, &m, 2).to_vec();
        if let Some(entry) = indexes.iter_mut().find(|(k, _)| *k == g) {
            entry.1 = kind;
        } else {
            indexes.push((g, kind));
        }
    }

    let body = slice(&clean, opening + 1, span.1);
    indexes.retain(|(g, _)| {
        let g_esc: String = escape(g).iter().collect();
        re(&format!(r"\b{g_esc}\b")).search(body, 0).is_some()
    });
    if pointers.is_empty() || indexes.is_empty() || contains(body, "__repair_index") {
        return Some(vec![]);
    }

    let stmt_re = re(r"[^;{}]+;");
    let control = re(r"\b(?:if|for|while|do|else|switch|case|default|goto|sizeof)\b|[?:#]");
    let call = re(r"(?:[A-Za-z_]\w*|\]|\))\s*\(\s*(?!\s*\*)");
    let declaration = re(r"\s*(?:(?:struct|union|unsigned|signed|const|volatile|static|register)\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*\s*(?:=(?!=)|\[|;|,)");
    let cast = re(r"\(\s*(?:(?:struct|union|unsigned|signed|const|volatile)\s+)*[A-Za-z_]\w*[\s*]*\)");

    let mut out = vec![];
    for hit in stmt_re.find_all(body) {
        let hit_start = hit[0].unwrap();
        let statement = &body[hit_start..hit[1].unwrap()];
        if control.search(statement, 0).is_some()
            || declaration.match_at(statement, 0).is_some()
            || call.search(&sub(&cast, statement, &[' ']), 0).is_some()
        {
            continue;
        }
        if statement.iter().filter(|&&c| c == '(').count() != statement.iter().filter(|&&c| c == ')').count() {
            continue;
        }
        let lead = statement.len() - lstrip(statement).len();
        for (start, end, idx_pos) in sites(statement, &pointers, &indexes) {
            let at = opening + 1 + hit_start + lead;
            let first = opening + 1 + hit_start + start;
            let last = opening + 1 + hit_start + end;
            let line = (rfind_char(source, '\n', at) + 1) as usize;
            let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let (index_name, index_kind) = &indexes[idx_pos];

            let mut child = Vec::with_capacity(source.len() + 64);
            child.extend_from_slice(&source[..opening + 1]);
            child.extend("\n    ".chars());
            child.extend_from_slice(index_kind);
            child.extend(" __repair_index;".chars());
            child.extend_from_slice(&source[opening + 1..at]);
            child.extend("__repair_index = ".chars());
            child.extend_from_slice(index_name);
            child.extend(";\n".chars());
            child.extend_from_slice(&indent);
            child.extend_from_slice(&source[at..first]);
            child.extend("__repair_index".chars());
            child.extend_from_slice(&source[last..]);

            out.push((cs(FAMILY), child));
            if out.len() >= MAX_CHILDREN {
                return Some(out);
            }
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
        "global_index_staged.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header: Option<Text> = if a.len() <= 2 || a[2] == "none" || (ffi && (a[2] == "0" || a[2] == "[]")) {
                Some(vec![])
            } else if ffi && !a[2].starts_with("u:") {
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
