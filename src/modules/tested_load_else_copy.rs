//! tested_load_else_copy.py: a pointer loaded, tested and otherwise rebuilt: the load in a local of its own, copied in
//! the `else` arm. `variants(source, name)`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::wave3_m_util::{lstrip, rstrip, sub};
use super::{cs, escape};

const FAMILY: &str = "tested_load_else_copy";
const LIMIT: usize = 4;

/// `_close(clean, at)`: the position of the `}` that brings the brace depth, counted from `at`, back to zero.
fn close_brace(clean: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (position, &c) in clean.iter().enumerate().skip(at) {
        depth += (c == '{') as i64;
        depth -= (c == '}') as i64;
        if depth == 0 {
            return Some(position);
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let site = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<v>{IDENT})[ \t]*=[ \t]*(?P<load>[^;\n(){{}}=]*(?:->|\*)[^;\n(){{}}=]*);[ \t]*\n[ \t]*if[ \t]*\([ \t]*(?:(?P=v)[ \t]*==[ \t]*(?:NULL|0)|!(?P=v))[ \t]*\)[ \t]*{{"
    ));
    let (g_indent, g_v, g_load) = (site.names["indent"], site.names["v"], site.names["load"]);
    let else_rx = re(r"\s*else\b");
    let mut out: Vec<Vec<char>> = vec![];
    for hit in finditer(&site, clean, part.opening + 1, part.end) {
        let v = group(clean, &hit, g_v);
        let (hs, he) = span(&hit, 0);
        let Some(closing) = close_brace(clean, he - 1) else { continue };
        if else_rx.match_at(clean, closing + 1).is_some() {
            continue;
        }
        let w: String = escape(v).iter().collect();
        let word = re(&format!(r"(?<![\w.>]){w}\b"));
        let cut = &clean[..closing.min(clean.len())];
        let Some(inner) = (if he <= closing { word.search(cut, he) } else { None }) else { continue };
        let Some(assigned) = re(&format!(r"{w}\s*=(?!=)([^;]*);")).match_at(clean, inner[0].unwrap()) else { continue };
        if word.search(group(clean, &assigned, 1), 0).is_some() {
            continue;
        }
        let declared = re_m(&format!(r"^[ \t]*(?P<type>{IDENT}(?:[ \t]+{IDENT})*)[ \t]*\*[ \t]*{w}[ \t]*;[ \t]*$"));
        let ty_g = declared.names["type"];
        let Some(declaration) = finditer(&declared, clean, part.opening + 1, part.end).into_iter().next() else { continue };
        let ty = group(clean, &declaration, ty_g);
        let first: String = ty.iter().collect::<String>().split_whitespace().next().unwrap_or("").to_string();
        if first == "return" || first == "goto" {
            continue;
        }
        let mut fresh = cs(&format!("{w}_loaded"));
        let mut number = 0;
        while re(&format!(r"\b{}\b", fresh.iter().collect::<String>())).search(clean, 0).is_some() {
            number += 1;
            fresh = cs(&format!("{w}_loaded{number}"));
        }
        let indent = group(clean, &hit, g_indent);
        let load = rstrip(lstrip(&source[span(&hit, g_load).0..span(&hit, g_load).1])).to_vec();
        let head0 = &source[hs..he];
        let nl = head0.iter().position(|&c| c == '\n').unwrap();
        let mut head = indent.to_vec();
        head.extend_from_slice(&fresh);
        head.extend(cs(" = "));
        head.extend_from_slice(&load);
        head.extend(cs(";\n"));
        head.extend_from_slice(&head0[nl + 1..]);
        let head = sub(&re(&format!(r"(?<![\w.>]){w}\b(?=\s*(?:==|\)))")), &fresh, &head, 0);
        let mut tail = cs(" else {\n");
        tail.extend_from_slice(indent);
        tail.extend(cs("    "));
        tail.extend_from_slice(v);
        tail.extend(cs(" = "));
        tail.extend_from_slice(&fresh);
        tail.extend(cs(";\n"));
        tail.extend_from_slice(indent);
        tail.push('}');
        let mut decl = cs("\n    ");
        decl.extend_from_slice(ty);
        decl.extend(cs(" *"));
        decl.extend_from_slice(&fresh);
        decl.push(';');
        let de = declaration[1].unwrap();
        let edits: Vec<Edit> = vec![(hs, he, head), (closing + 1, closing + 1, tail), (de, de, decl)];
        let text = edit(source, &edits);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "tested_load_else_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
