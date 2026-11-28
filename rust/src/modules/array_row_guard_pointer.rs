//! array_row_guard_pointer.py: stage a pointer to a fixed-width array row before a simple guard.
//!
//! `dispatch` returns `"ni"` when `header` is explicitly `None` (`"none"`, Python raises `TypeError` on
//! `source + '\n' + None`), when a list `flags` contains non-string items, or when `brace_pairs` returns outer
//! `None`. Unlike `byte_compare_local_swap` et al., when `flags` is a `str`, Python runs `flags.split()` before
//! checking prefixes.
use super::arm_block_support::brace_pairs;
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, re_m, rstrip, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "array_row_guard_pointer";
const LOCAL: &str = "__repair_guard_row";
const LIMIT: usize = 6;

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
    s.split('.').all(|h| !h.is_empty() && u32::from_str_radix(h, 16).ok().and_then(char::from_u32).is_some())
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out = vec![];
    let mut cur = Text::new();
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn has_bad_flags_wire(arg: Option<&str>) -> Option<bool> {
    let Some(raw) = arg else { return Some(false) };
    if raw == "none" {
        return Some(false);
    }
    let prefixes = [
        cs("-D"),
        cs("-include"),
        cs("-imacros"),
        cs("-Wp,"),
        cs("-Xpreprocessor"),
        cs("@"),
    ];
    if raw.starts_with('[') && raw.ends_with(']') {
        for item in super::fmt::items(raw) {
            if !is_valid_wire_str(item) {
                return None;
            }
            let f = super::fmt::text(item);
            if prefixes.iter().any(|p| f.starts_with(p)) {
                return Some(true);
            }
        }
        return Some(false);
    }
    if !is_valid_wire_str(raw) {
        return None;
    }
    let words = split_ws(&super::fmt::text(raw));
    Some(words.iter().any(|f| prefixes.iter().any(|p| f.starts_with(p))))
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    let prefixes = [
        cs("-D"),
        cs("-include"),
        cs("-imacros"),
        cs("-Wp,"),
        cs("-Xpreprocessor"),
        cs("@"),
    ];
    if flags.iter().any(|f| prefixes.iter().any(|p| f.starts_with(p))) {
        return Some(vec![]);
    }
    variants_checked(source, name, header)
}

fn variants_checked(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut raw_context = Vec::with_capacity(source.len() + 1 + header.len());
    raw_context.extend_from_slice(source);
    raw_context.push('\n');
    raw_context.extend_from_slice(header);
    let context = blank(&raw_context);

    if re_m(
        r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:asm|__asm__|setjmp|longjmp|__LINE__|__COUNTER__|__builtin_\w*|class|namespace|template|operator)\b|::",
    )
    .search(&context, 0)
    .is_some()
    {
        return Some(vec![]);
    }

    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let body = part.body();
    if re(&format!(r"\b{LOCAL}\b")).search(&context, 0).is_some()
        || re(r"\b(?:volatile|_Atomic|typedef)\b|\bgoto\s*\*").search(body, 0).is_some()
    {
        return Some(vec![]);
    }

    let pairs_opt = brace_pairs(clean, part.opening as isize, part.end as isize)?;
    let Some(pairs) = pairs_opt else { return Some(vec![]) };

    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&context)
        .iter()
        .map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();

    let local_text = cs(LOCAL);
    let declarations = re_m(&format!(
        r"^[ \t]*(?P<type>{IDENT})\s*\(\s*\*\s*(?P<row>{IDENT})\s*\)\s*\[\s*(?P<width>[1-9][0-9]*)\s*\]\s*;"
    ));
    let mut result = vec![];
    for decl in declarations.find_all(body) {
        let element = gn(body, &decl, &declarations, "type");
        let row = gn(body, &decl, &declarations, "row");
        let (row_start, _) = gspan(&decl, &declarations, "row").unwrap();
        let pos = part.opening + 1 + row_start;
        let esc_elem = escape(&element);
        let type_shadow = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"(?:\s+\**\s*|\s*\*+\s*)"),
                &esc_elem,
                &cs(r"\s*(?=[;=,\[])"),
            ],
            0,
        );
        if pairs.iter().any(|&(a, b)| part.opening < a && a < pos && pos < b)
            || macros.contains(&element)
            || macros.contains(&row)
            || macros.contains(&local_text)
            || type_shadow.search(body, 0).is_some()
        {
            continue;
        }
        let esc_row = escape(&row);
        let shadow = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"(?:\s+\**\s*|\s*\*+\s*)"),
                &esc_row,
                &cs(r"\s*(?=[;=,\[])"),
            ],
            0,
        );
        let typeof_shadow = rx(
            &[
                &cs(r"\b(?:__typeof__|typeof)\s*\([^;{}]*\)\s*\**\s*"),
                &esc_row,
                &cs(r"\s*(?=[;=,\[])"),
            ],
            0,
        );
        let multi = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"\s+[^;{}()]*,\s*\**\s*"),
                &esc_row,
                &cs(r"\s*(?:[;=,\[])"),
            ],
            0,
        );
        let row_array_count = rx(&[&cs(r"\b"), &esc_row, &cs(r"\s*\)\s*\[")], 0).find_all(body).len();
        if row_array_count != 1
            || shadow.search(body, 0).is_some()
            || typeof_shadow.search(body, 0).is_some()
            || multi.search(body, 0).is_some()
        {
            continue;
        }

        let pattern = rx(
            &[
                &cs(r"(?m)^(?P<indent>[ \t]*)(?P<guard>if\s*\(\s*(?P<access>"),
                &esc_row,
                &cs(r"\s*\[\s*(?P<index>"),
                &cs(IDENT),
                &cs(r")\s*\]\s*\[\s*(?P<column>"),
                &cs(IDENT),
                &cs(r")\s*\])\s*(?:==|!=)\s*(?:0[xX][0-9a-fA-F]+|[0-9]+)\s*\))"),
            ],
            0,
        );
        for hit in pattern.find_all(body) {
            let index = gn(body, &hit, &pattern, "index");
            let column = gn(body, &hit, &pattern, "column");
            let volatile_index = rx(
                &[
                    &cs(r"\b(?:volatile|_Atomic)\b[^;\n]*\b(?:"),
                    &escape(&index),
                    &cs("|"),
                    &escape(&column),
                    &cs(r")\b"),
                ],
                0,
            );
            let (gs, _) = gspan(&hit, &pattern, "guard").unwrap();
            let prev = rstrip(slice(body, 0, gs));
            let prev_ok = match prev.last() {
                None => true,
                Some(&c) => matches!(c, ';' | '{' | '}'),
            };
            if macros.contains(&index)
                || macros.contains(&column)
                || volatile_index.search(&context, 0).is_some()
                || !prev_ok
            {
                continue;
            }

            let at = part.opening + 1;
            let start = at + gs;
            let (acc_s, acc_e) = gspan(&hit, &pattern, "access").unwrap();
            let access_start = at + acc_s;
            let access_end = at + acc_e;
            let row_access_re = rx(
                &[&esc_row, &cs(r"\s*\[\s*"), &escape(&index), &cs(r"\s*\]")],
                0,
            );
            let Some(row_access) = row_access_re.match_at(slice(clean, access_start, access_end), 0) else {
                continue;
            };
            let indent = gn(body, &hit, &pattern, "indent");

            let mut decl_ins = cs("\n    ");
            decl_ins.extend_from_slice(&element);
            decl_ins.extend_from_slice(&cs(" *"));
            decl_ins.extend_from_slice(&local_text);
            decl_ins.push(';');

            let mut insertion = local_text.clone();
            insertion.extend_from_slice(&cs(" = "));
            insertion.extend_from_slice(&row);
            insertion.push('[');
            insertion.extend_from_slice(&index);
            insertion.extend_from_slice(&cs("];\n"));
            insertion.extend_from_slice(&indent);

            let edits: [Edit; 3] = [
                (at, at, decl_ins),
                (start, start, insertion),
                (access_start, access_start + row_access[1].unwrap(), local_text.clone()),
            ];
            result.push((FAMILY.to_string(), edit(source, &edits)));
            if result.len() >= LIMIT {
                return Some(result);
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_row_guard_pointer.variants" => {
            if a.len() < 2 || !is_valid_wire_str(a[0]) || !is_valid_wire_str(a[1]) {
                return Some("ni".to_string());
            }
            let Some(bad_flags) = has_bad_flags_wire(a.get(3).copied()) else {
                return Some("ni".to_string());
            };
            if bad_flags {
                return Some("[]".to_string());
            }
            if a.len() > 2 && !is_valid_wire_str(a[2]) {
                return Some("ni".to_string());
            }
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants_checked(&text(a[0]), &text(a[1]), &header) {
                None => "ni".to_string(),
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            })
        }
        _ => None,
    }
}
