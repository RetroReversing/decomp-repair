//! copy_back_drop.py: a no-op copy-back (`a = b; b = a;`) taken out, with the next statement read before the copy.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::wave5_l_util::*;
use super::cs;

const LIMIT: usize = 12;

fn is_type(t: &[char]) -> bool {
    let s: String = t.iter().collect();
    ["u8", "s8", "u16", "s16", "u32", "s32", "f32", "f64", "char", "short", "int", "long", "unsigned", "signed", "void", "float", "double", "sizeof"]
        .contains(&s.as_str())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let pair = re(&format!(
        r"(?P<first>(?<=[;{{}}:])[ \t]*\n?[ \t]*(?P<a>{IDENT})\s*=\s*(?P<b>{IDENT})\s*;)(?P<second>\s*(?P=b)\s*=\s*(?P=a)\s*;)"
    ));
    let next = re(&format!(r"\s*(?P<stmt>(?P<dest>{IDENT})\s*=(?!=)[^;{{}}]*;)"));
    let calls_re = re(r"\b([A-Za-z_]\w*)\s*\(");
    let mut out: Vec<Text> = vec![];
    for hit in finditer(&pair, clean, part.opening + 1, part.end) {
        let (a, b) = (group(clean, &hit, 2), group(clean, &hit, 3));
        if a == b {
            continue;
        }
        let (first, second) = (span(&hit, 1), span(&hit, 4));
        let (a_span, b_esc) = (span(&hit, 2), esc(b));
        out.push(edit(source, &[(second.0, second.1, vec![])]));
        let Some(following) = next.match_at(clean, second.1) else { continue };
        let (st, dest) = (span(&following, 1), group(clean, &following, 2));
        let stmt = &source[st.0..st.1];
        let eq = stmt.iter().position(|&c| c == '=').unwrap();
        let rhs = &stmt[eq + 1..];
        let called = finditer(&calls_re, rhs, 0, rhs.len()).iter().any(|m| !is_type(group(rhs, m, 1)));
        let a_re = re(&format!(r"\b{}\b", esc(a)));
        if dest == a
            || dest == b
            || re(&format!(r"\b{b_esc}\b")).search(rhs, 0).is_none()
            || a_re.search(stmt, 0).is_some()
            || rhs.windows(2).any(|w| w == ['+', '+'] || w == ['-', '-'])
            || called
        {
            continue;
        }
        let ls = source[..a_span.0].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
        let indent: Text = source[ls..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let firsttext = &source[a_span.0..first.1];
        let mut moved = cs("\n");
        moved.extend(indent);
        moved.extend_from_slice(firsttext);
        out.push(edit(source, &[(a_span.0, first.1, stmt.to_vec()), (second.0, st.1, moved)]));
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| ("copy_back_drop".to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "copy_back_drop.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
