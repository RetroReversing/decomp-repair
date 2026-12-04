//! flatten_inverted_if_ladder.py: flatten an inverted outer `if` around a complete inner `if`/`else`.
//! Returns `"ni"` from `dispatch` when `header` is `None` (`"none"` on the wire), because Python raises `TypeError`
//! on `source + '\n' + None`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, group, re, re_m, slice, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "flatten_inverted_if_ladder";
const LIMIT: usize = 12;

fn block(clean: &[char], after: usize, limit: usize) -> Option<(usize, usize)> {
    let ws_brace = re(r"\s*\{");
    let hit = ws_brace.match_at(slice(clean, after, limit), 0)?;
    let opening = after + hit[1].unwrap() - 1;
    let end = close(clean, opening, '{', '}')?;
    if end <= limit { Some((opening, end)) } else { None }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let part = view(source, name);
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);
    let Some(part) = part else { return vec![] };
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&context, 0).is_some() {
        return vec![];
    }
    let macro_re = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = macro_re
        .find_all(&context)
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let clean = &part.clean;
    let pattern = re(&format!(r"\bif\s*\(\s*([^(){{}};]+?)\s*!=\s*({NUMBER})\s*\)"));
    let inner_if_re = re(r"\s*if\s*\(");
    let else_re = re(r"\s*else\b");
    let ident_re = re(IDENT);
    let bad_affected_re = re_m(&format!(r"^\s*#|\b(?:goto|case|default)\b|(?<![\w?:]){IDENT}\s*:(?!:)"));
    let mut result = Vec::new();
    let body_region = slice(clean, part.opening, part.end);
    for hit in pattern.find_all(body_region) {
        let start = part.opening + hit[0].unwrap();
        let after = part.opening + hit[1].unwrap();
        let Some(outer) = block(clean, after, part.end) else { continue };
        let Some(inner) = inner_if_re.match_at(slice(clean, outer.0 + 1, outer.1 - 1), 0) else { continue };
        let paren = outer.0 + 1 + inner[1].unwrap() - 1;
        let Some(inner_cond) = close_paren(clean, paren) else { continue };
        let Some(inner_yes) = block(clean, inner_cond, outer.1 - 1) else { continue };
        let Some(els) = else_re.match_at(slice(clean, inner_yes.1, outer.1 - 1), 0) else { continue };
        let Some(inner_no) = block(clean, inner_yes.1 + els[1].unwrap(), outer.1 - 1) else { continue };
        if !strip(slice(clean, inner_no.1, outer.1 - 1)).is_empty() {
            continue;
        }
        let Some(outer_else) = else_re.match_at(slice(clean, outer.1, part.end), 0) else { continue };
        let Some(outer_no) = block(clean, outer.1 + outer_else[1].unwrap(), part.end) else { continue };
        let affected = slice(clean, start, outer_no.1);
        if ident_re.find_all(affected).iter().any(|m| macros.contains(group(affected, m, 0)))
            || bad_affected_re.search(affected, 0).is_some()
        {
            continue;
        }
        let s1 = span(&hit, 1);
        let s2 = span(&hit, 2);
        let lhs = strip(slice(source, part.opening + s1.0, part.opening + s1.1));
        let rhs = slice(source, part.opening + s2.0, part.opening + s2.1);
        let cond = slice(source, paren + 1, inner_cond - 1);
        let mut text = Vec::new();
        text.extend_from_slice(&cs("if ("));
        text.extend_from_slice(lhs);
        text.extend_from_slice(&cs(" == "));
        text.extend_from_slice(rhs);
        text.extend_from_slice(&cs(") "));
        text.extend_from_slice(slice(source, outer_no.0, outer_no.1));
        text.extend_from_slice(&cs(" else if ("));
        text.extend_from_slice(cond);
        text.extend_from_slice(&cs(") "));
        text.extend_from_slice(slice(source, inner_yes.0, inner_yes.1));
        text.extend_from_slice(&cs(" else "));
        text.extend_from_slice(slice(source, inner_no.0, inner_no.1));
        result.push((FAMILY.to_string(), edit(source, &[(start, outer_no.1, text)])));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "flatten_inverted_if_ladder.variants" => {
            if a.len() > 2 && a[2] == "none" {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| {
                tuple(&[s(&cs(f)), s(t)])
            }))
        }
        _ => None,
    }
}
