//! hold_field_ladder.py: hold a nonvolatile record field shared by consecutive if/else-if checks.
//! Returns `"ni"` in `dispatch` when `header=None` (`_blank(None)` raises `TypeError`).
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "hold_field_ladder";
const LIMIT: usize = 8;

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let part = view(source, name);
    let mut context = blank(source);
    context.push('\n');
    context.extend(blank(header));
    let Some(part) = part else { return vec![] };
    if re(r"\b__(?:LINE|COUNTER)__\b").search(&context, 0).is_some() {
        return vec![];
    }
    let macros: BTreeSet<Text> = re_m(&format!(r"^\s*#\s*(?:define|undef)\s+({IDENT})\b"))
        .find_all(&context)
        .into_iter()
        .map(|m| group(&context, &m, 1).to_vec())
        .collect();
    let pattern = re(&format!(
        r"\bif\s*\(\s*({IDENT})\s*\[\s*({IDENT})\s*\]\s*\.\s*({IDENT})\s*==\s*{NUMBER}\s*\)"
    ));
    let mut result = vec![];
    let region = slice(&part.clean, part.opening, part.end);
    let brace_re = re(r"\s*\{");
    let volatile_re = re(r"\bvolatile\b");

    for hit in pattern.find_all(region) {
        let array = group(region, &hit, 1);
        let index = group(region, &hit, 2);
        let field = group(region, &hit, 3);
        if macros.contains(array) || macros.contains(index) || macros.contains(field) {
            continue;
        }
        let a_esc: String = escape(array).iter().collect();
        let Some(decl) = re(&format!(r"\bextern\s+({IDENT})\s+{a_esc}\s*\[\s*\]\s*;")).search(&context, 0) else {
            continue;
        };
        let struct_type = group(&context, &decl, 1);
        if macros.contains(struct_type) {
            continue;
        }
        let st_esc: String = escape(struct_type).iter().collect();
        let Some(st_hit) = re(&format!(r"\btypedef\s+struct\s*\{{([^{{}}]*)\}}\s*{st_esc}\s*;")).search(&context, 0) else {
            continue;
        };
        let st_body = group(&context, &st_hit, 1);
        if volatile_re.search(st_body, 0).is_some() {
            continue;
        }
        let f_esc: String = escape(field).iter().collect();
        let Some(member) = re(&format!(r"\b({INTEGER})\s+{f_esc}\s*;")).search(st_body, 0) else {
            continue;
        };
        let mtype = group(st_body, &member, 1);
        if macros.contains(mtype) {
            continue;
        }
        let mt_esc: String = escape(mtype).iter().collect();
        if re(&format!(r"\btypedef\b[^;]*\bvolatile\b[^;]*\b{mt_esc}\s*;")).search(&context, 0).is_some() {
            continue;
        }
        let start = part.opening + hit[0].unwrap();
        let before = rstrip(slice(&part.clean, part.opening + 1, start));
        if let Some(&last) = before.last() {
            if !";{}:".contains(last) {
                continue;
            }
        }
        let end_if = part.opening + hit[1].unwrap();
        let Some(brace) = brace_re.match_at(slice(&part.clean, end_if, part.end), 0) else {
            continue;
        };
        let Some(first_end) = close(&part.clean, end_if + brace[1].unwrap() - 1, '{', '}') else {
            continue;
        };
        let i_esc: String = escape(index).iter().collect();
        let Some(second) = re(&format!(
            r"\s*else\s+if\s*\(\s*{a_esc}\s*\[\s*{i_esc}\s*\]\s*\.\s*{f_esc}\s*!=\s*0\s*\)"
        ))
        .match_at(slice(&part.clean, first_end, part.end), 0) else {
            continue;
        };
        if re(&format!(r"\b(?:{INTEGER}|{IDENT})\s+\*?\s*{a_esc}\s*(?:[;=,\[])"))
            .search(part.body(), 0)
            .is_some()
        {
            continue;
        }
        let field_str: String = field.iter().collect();
        let temp = cs(&format!("__repair_held_{field_str}"));
        let temp_esc: String = escape(&temp).iter().collect();
        if re(&format!(r"\b{temp_esc}\b")).search(&context, 0).is_some() {
            continue;
        }
        let expr_re = re(&format!(r"{a_esc}\s*\[\s*{i_esc}\s*\]\s*\.\s*{f_esc}"));
        let first_expr = expr_re.search(slice(&part.clean, start, end_if), 0).unwrap();
        let second_expr = expr_re.search(slice(&part.clean, first_end, first_end + second[1].unwrap()), 0).unwrap();
        let a_pos = start + first_expr[0].unwrap();
        let b_pos = first_end + second_expr[0].unwrap();
        let expr = slice(source, a_pos, start + first_expr[1].unwrap());

        let mut decl_rep = cs("\n    ");
        decl_rep.extend_from_slice(mtype);
        decl_rep.push(' ');
        decl_rep.extend_from_slice(&temp);
        decl_rep.push(';');

        let mut assign_rep = temp.clone();
        assign_rep.extend(" = ".chars());
        assign_rep.extend_from_slice(expr);
        assign_rep.extend(";\n".chars());

        let edits = [
            (part.opening + 1, part.opening + 1, decl_rep),
            (start, start, assign_rep),
            (a_pos, start + first_expr[1].unwrap(), temp.clone()),
            (b_pos, first_end + second_expr[1].unwrap(), temp),
        ];
        result.push((cs(FAMILY), edit(source, &edits)));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

fn is_ffi(a: &[&str]) -> bool {
    a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hold_field_ladder.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2
                || a[0] == "none"
                || a[1] == "none"
                || (a.len() > 2 && a[2] == "none")
                || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:") || (a.len() > 2 && !a[2].starts_with("u:"))))
            {
                return Some("ni".into());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &header);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
