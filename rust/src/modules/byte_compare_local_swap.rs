//! byte_compare_local_swap.py: swap an indexed `u8` byte read and a plain `u8` local across `<`, `>`, `<=`, `>=`.
//!
//! `dispatch` returns `"ni"` when `header` is explicitly `None` (`"none"`), since Python raises `TypeError` on
//! `source + '\n' + None`, or when a list `flags` contains non-string items. When `flags` is a `str`, Python
//! iterates it character by character, so only `'@'` matches the forbidden flag prefixes.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "byte_compare_local_swap";
const LIMIT: usize = 8;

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

fn has_bad_flags_wire(arg: Option<&str>) -> Option<bool> {
    let Some(raw) = arg else { return Some(false) };
    if raw == "none" {
        return Some(false);
    }
    if raw.starts_with('[') && raw.ends_with(']') {
        let prefixes = [
            cs("-D"),
            cs("-include"),
            cs("-imacros"),
            cs("-Wp,"),
            cs("-Xpreprocessor"),
            cs("@"),
        ];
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
    Some(super::fmt::text(raw).contains(&'@'))
}

fn flip_op(op: &[char]) -> &'static str {
    match op {
        ['<'] => ">",
        ['>'] => "<",
        ['<', '='] => ">=",
        ['>', '='] => "<=",
        _ => unreachable!(),
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let prefixes = [
        cs("-D"),
        cs("-include"),
        cs("-imacros"),
        cs("-Wp,"),
        cs("-Xpreprocessor"),
        cs("@"),
    ];
    if flags.iter().any(|f| prefixes.iter().any(|p| f.starts_with(p))) {
        return vec![];
    }
    variants_checked(source, name, header)
}

fn variants_checked(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let mut context = Vec::with_capacity(source.len() + 1 + header.len());
    context.extend_from_slice(source);
    context.push('\n');
    context.extend_from_slice(header);

    if re(r"\b(?:class|namespace|template|operator)\b|::").search(&context, 0).is_some() {
        return vec![];
    }
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\bvolatile\b").search(&context, 0).is_some() {
        return vec![];
    }

    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|_Atomic)\b").search(body, 0).is_some()
    {
        return vec![];
    }

    let dir_re = re_m(r"^\s*#.*(?:\\\n.*)*");
    let mut directives = Text::new();
    for (idx, m) in dir_re.find_all(&context).iter().enumerate() {
        if idx > 0 {
            directives.push('\n');
        }
        directives.extend_from_slice(&context[m[0].unwrap()..m[1].unwrap()]);
    }

    let def_re = re_m(&format!(r"^\s*#\s*define\s+({IDENT})\b"));
    let macros: BTreeSet<Text> = def_re
        .find_all(&directives)
        .iter()
        .map(|m| directives[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();

    let ident_re = re(IDENT);
    if ident_re.find_all(body).iter().any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(&cs("if"))
        || macros.contains(&cs("u8"))
        || macros.contains(name)
    {
        return vec![];
    }

    let pattern = re(&format!(
        r"\bif\s*\(\s*(?P<read>\(\s*u8\s*\)\s*\*\s*\(\s*{IDENT}\s*\+\s*{IDENT}\s*\))\s*(?P<op><=|>=|<|>)\s*(?P<local>{IDENT})\s*\)"
    ));
    let body_blank = blank(body);
    let mut result = vec![];
    for m in finditer(&pattern, clean, part.opening + 1, part.end) {
        let local = gn(clean, &m, &pattern, "local");
        let decl_re = rx(
            &[&cs(r"(?m)^[ \t]*u8\s+"), &escape(&local), &cs(r"\s*;")],
            0,
        );
        if decl_re.search(&body_blank, 0).is_none() {
            continue;
        }
        let (rs, re_) = gspan(&m, &pattern, "read").unwrap();
        let (_, le) = gspan(&m, &pattern, "local").unwrap();
        let op = gn(clean, &m, &pattern, "op");
        let mut expression = local;
        expression.push(' ');
        expression.extend(cs(flip_op(&op)));
        expression.push(' ');
        expression.extend_from_slice(&source[rs..re_]);
        let edits: [Edit; 1] = [(rs, le, expression)];
        result.push((FAMILY.to_string(), edit(source, &edits)));
        if result.len() >= LIMIT {
            return result;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_compare_local_swap.variants" => {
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
            let res = variants_checked(&text(a[0]), &text(a[1]), &header);
            Some(list(&res, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
