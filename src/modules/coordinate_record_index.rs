//! coordinate_record_index.py: stage a record index and paired coordinate addresses as one candidate.
//! Public Python-named function: `variants(source, name, header='', flags=None)`. Hands back (`None`) when Python would
//! raise (the paired child has no view of the function).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::paired_coordinate_address::{byte_record_index, definitions, re_ci, variants as paired_variants};
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::wave21a_util::esc;
use super::wave31a_util::{count_sub, mget, parse_flags, replace_sub};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "coordinate_record_index";

fn idents(t: &[char]) -> Vec<Text> {
    re(IDENT).find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let clean = blank(source);
    let hclean = blank(header);
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(&hclean);
    let fresh = ["__repair_coordinate_record_index", "__repair_coordinate_record_offset"];
    if fresh.iter().any(|n| re(&format!(r"\b{n}\b")).search(&context, 0).is_some()) {
        return Some(vec![]);
    }
    let macros = definitions(&context);
    let mut results: Vec<(String, Text)> = vec![];
    let scope = re(&format!(
        r"\{{\s*u32\s+(__repair_coord_offset(_\d+|))\s*,\s*(__repair_coord_base\2)\s*;\s*u16\s*\*\s*(__repair_coord_x\2)\s*,\s*\*\s*(__repair_coord_y\2)\s*;"
    ));
    for (_, child) in paired_variants(source, name, header, flags) {
        let text = blank(&child);
        let part = view(&child, name)?;
        let from = text[..part.opening].iter().rposition(|&c| c == '}').map_or(0, |p| p + 1);
        let active = slice(&text, from, part.end).to_vec();
        for m in finditer(&scope, &text, part.opening, part.end) {
            let ms = m[0].unwrap();
            let Some(end) = close(&text, ms, '{', '}') else { continue };
            let body = slice(&text, ms, end).to_vec();
            let off = group(&text, &m, 1).to_vec();
            let (base, x, y) = (group(&text, &m, 3).to_vec(), group(&text, &m, 4).to_vec(), group(&text, &m, 5).to_vec());
            let offset = re(&format!(r"\b{}\s*=\s*\(u32\)\s*({IDENT}\s*\.\s*{IDENT})\s*\*\s*4\s*;", esc(&off)));
            let Some(o) = offset.search(&body, 0) else { continue };
            let index = group(&body, &o, 1).to_vec();
            if !byte_record_index(&index, &text, &hclean, &macros, &active) {
                continue;
            }
            let ids = idents(&index);
            let (outer, field) = (ids[0].clone(), ids[1].clone());
            let outer_body = mget(&macros, &outer)?.2.clone();
            let Some(obj) = re_ci(&format!(r"\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*")).match_at(&outer_body, 0) else { continue };
            let (obj1, param) = (group(&outer_body, &obj, 1).to_vec(), group(&outer_body, &obj, 2).to_vec());
            let arr_body = &mget(&macros, &obj1)?.2;
            let array = super::pattern_repairs::lstrip(super::pattern_repairs::rstrip(arr_body)).to_vec();
            let decl = re(&format!(r"\bextern\s+({IDENT})\s+{}\s*\[\s*\]\s*;", esc(&array)));
            let Some(d) = decl.search(&text, 0) else { continue };
            let record = group(&text, &d, 1).to_vec();
            let pw = re(&format!(r"\b{}\b", esc(&param)));
            if macros.iter().any(|(n, _, b)| *n != outer && pw.search(b, 0).is_some()) {
                continue;
            }
            let p = esc(&param);
            let mutate = re(&format!(r"(?:(?&)\s*\b{p}\b|\b{p}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{p}\b)"));
            if mutate.search(&active, 0).is_some() {
                continue;
            }
            let access = re(&format!(r"\b{}\s*\.\s*{}\b", esc(&outer), esc(&field)));
            let uses = finditer(&access, &body, 0, body.len());
            if uses.len() < 2 {
                continue;
            }
            let original = slice(&child, ms, end).to_vec();
            let replacement = cat(&[&cs("(("), &record, &cs(" *)((u8 *)"), &array, &cs(" + "), &cs(fresh[1]), &cs("))->"), &field]);
            let edits: Vec<_> = uses.iter().map(|u| (u[0].unwrap(), u[1].unwrap(), replacement.clone())).collect();
            let mut body_out = edit(&original, &edits);
            let old = cat(&[&cs("do { "), &x, &cs(" = (u16 *)("), &off, &cs(" + "), &base, &cs("); } while (0); "), &y, &cs(" = (u16 *)("), &base, &cs(" + "), &off, &cs(");")]);
            let new = cat(&[&cs("do { "), &y, &cs(" = (u16 *)("), &base, &cs(" + "), &off, &cs("); } while (0); "), &x, &cs(" = (u16 *)("), &off, &cs(" + "), &base, &cs(");")]);
            if count_sub(&body_out, &old) != 1 {
                continue;
            }
            body_out = replace_sub(&body_out, &old, &new);
            let prefix = cat(&[&cs("{ u32 "), &cs(fresh[1]), &cs(", "), &cs(fresh[0]), &cs("; "), &cs(fresh[0]), &cs(" = "), &param, &cs(" & 0xFFFF; do { "), &cs(fresh[1]), &cs(" = "), &cs(fresh[0]), &cs(" * sizeof("), &record, &cs("); } while (0); ")]);
            let full = cat(&[&prefix, &body_out, &cs(" }")]);
            results.push((FAMILY.to_string(), edit(&child, &[(ms, end, full)])));
            break;
        }
    }
    results.truncate(6);
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "coordinate_record_index.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
