//! scoped_slot_base.py: hold an `extern char table[];` address in a block-scoped `__typeof__(table + 0)` local
//! at scaled slot assignments `dest = (idx * 4) + table;`.
//!
//! `dispatch` returns `"ni"` when `header` is explicitly `None` (`"none"`, Python raises `TypeError` on
//! `source + '\n' + None`) or when a list `flags` contains non-string items. When `flags` is a `str`, Python
//! iterates character by character so only `'@'` matches the forbidden prefixes.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave10_p_util::{gn, gspan};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "scoped_slot_base";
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
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b(?:volatile|_Atomic)\b").search(&context, 0).is_some() {
        return vec![];
    }

    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|setjmp|longjmp)\b").search(body, 0).is_some()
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

    let local = cs("__repair_site_base");
    let ident_re = re(IDENT);
    if ident_re.find_all(body).iter().any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(&cs("__typeof__"))
        || macros.contains(name)
        || macros.contains(&local)
        || re(r"\b__repair_site_base\b").search(clean, 0).is_some()
    {
        return vec![];
    }

    let sig_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0);
    let signatures = sig_re.find_all(slice(clean, 0, part.opening));
    let Some(last_sig) = signatures.last() else { return vec![] };
    let signature = last_sig[0].unwrap();

    let context_blank = blank(&context);
    let fn_slice = slice(clean, signature, part.end);
    let pattern = re_m(&format!(
        r"^[ \t]*(?P<stmt>(?P<dest>{IDENT})\s*=\s*\(\s*(?P<index>{IDENT})\s*\*\s*4\s*\)\s*\+\s*(?P<table>{IDENT})\s*;)"
    ));

    let mut sites: Vec<((Text, Text), Edit)> = vec![];
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let table = gn(clean, &hit, &pattern, "table");
        let esc_table = escape(&table);
        let extern_re = rx(&[&cs(r"\bextern\s+char\s+"), &esc_table, &cs(r"\s*\[\s*\]\s*;")], 0);
        if extern_re.search(&context_blank, 0).is_none() {
            continue;
        }
        let shadow_re = rx(
            &[
                &cs(r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*"),
                &cs(IDENT),
                &cs(r"\s*(?:\*\s*|\s+)"),
                &esc_table,
                &cs(r"\s*(?:[;=,\[)]|$)"),
            ],
            0,
        );
        let multi_re = rx(
            &[
                &cs(r"\b"),
                &cs(IDENT),
                &cs(r"\s+[^;{}()]*,\s*\**\s*"),
                &esc_table,
                &cs(r"\s*(?:[;=,\[])"),
            ],
            0,
        );
        if shadow_re.search(fn_slice, 0).is_some() || multi_re.search(fn_slice, 0).is_some() {
            continue;
        }
        let dest = gn(clean, &hit, &pattern, "dest");
        let index = gn(clean, &hit, &pattern, "index");
        let mut replacement = cs("{ __typeof__(");
        replacement.extend_from_slice(&table);
        replacement.extend_from_slice(&cs(" + 0) "));
        replacement.extend_from_slice(&local);
        replacement.extend_from_slice(&cs("; "));
        replacement.extend_from_slice(&local);
        replacement.extend_from_slice(&cs(" = "));
        replacement.extend_from_slice(&table);
        replacement.extend_from_slice(&cs("; "));
        replacement.extend_from_slice(&dest);
        replacement.extend_from_slice(&cs(" = "));
        replacement.extend_from_slice(&local);
        replacement.extend_from_slice(&cs(" + ("));
        replacement.extend_from_slice(&index);
        replacement.extend_from_slice(&cs(" * 4); }"));

        let (ss, se) = gspan(&hit, &pattern, "stmt").unwrap();
        sites.push(((dest, table), (ss, se, replacement)));
        if sites.len() >= LIMIT {
            break;
        }
    }

    let mut result: Vec<(String, Text)> = sites
        .iter()
        .map(|(_, site)| (FAMILY.to_string(), edit(source, std::slice::from_ref(site))))
        .collect();

    let mut keys: Vec<(Text, Text)> = vec![];
    for (k, _) in &sites {
        if !keys.contains(k) {
            keys.push(k.clone());
        }
    }
    for key in keys {
        let group: Vec<Edit> = sites
            .iter()
            .filter(|(target, _)| *target == key)
            .map(|(_, site)| site.clone())
            .collect();
        if group.len() > 1 {
            result.push((FAMILY.to_string(), edit(source, &group)));
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scoped_slot_base.variants" => {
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
