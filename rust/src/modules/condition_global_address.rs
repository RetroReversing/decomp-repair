//! condition_global_address.py: stage `&symbol` in a local pointer for an `extern u8` / `extern unsigned char`
//! symbol read at least twice in one `if (...) { ... }` condition.
//!
//! `dispatch` returns `"ni"` when `header` is explicitly `None` (`"none"`, Python raises `TypeError` on
//! `source + '\n' + None`) or when a list `flags` contains non-string items. When `flags` is a `str`, Python
//! iterates character by character so only `'@'` matches forbidden prefixes.
use super::csource::{blank, find_char, rfind_char};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, Edit};
use super::{cs, escape, rx};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "condition_global_address";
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
    if re_m(r"^\s*#\s*(?:include(?:_next)?|import)\b|\b__LINE__\b").search(&context, 0).is_some() {
        return vec![];
    }

    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening + 1, part.end);
    if re_m(r"^\s*#\s*(?:if|ifdef|ifndef|elif|else|endif)\b").search(body, 0).is_some()
        || re(r"\b(?:asm|__asm__|volatile|_Atomic|setjmp|longjmp|__LINE__)\b").search(body, 0).is_some()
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

    let pointer = cs("__repair_byte_address");
    let ident_re = re(IDENT);
    if ident_re.find_all(body).iter().any(|m| macros.contains(&body[m[0].unwrap()..m[1].unwrap()]))
        || macros.contains(&cs("if"))
        || macros.contains(name)
        || macros.contains(&pointer)
    {
        return vec![];
    }
    if re(&format!(
        r"\b(?!(?:return|else|case|goto)\b){IDENT}(?:\s+|\s*\*+\s*){IDENT}\s*\([^;{{}}]*\)\s*\{{"
    ))
    .search(body, 0)
    .is_some()
    {
        return vec![];
    }
    if re(r"\b__repair_byte_address\b").search(clean, 0).is_some() {
        return vec![];
    }

    let context_blank = blank(&context);
    let sym_re = re_m(&format!(r"^\s*extern\s+(u8|unsigned\s+char)\s+({IDENT})\s*;"));
    let symbols: Vec<(Text, Text)> = sym_re
        .find_all(&context_blank)
        .iter()
        .map(|m| {
            (
                group(&context_blank, m, 1).to_vec(),
                group(&context_blank, m, 2).to_vec(),
            )
        })
        .collect();

    let sig_re = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\(")], 0);
    let signatures = sig_re.find_all(slice(clean, 0, part.opening));
    let Some(last_sig) = signatures.last() else { return vec![] };
    let signature = last_sig[0].unwrap();

    let if_re = re(r"\bif\s*\(");
    let brace_re = re(r"\s*\{");
    let bad_cond_re = re(r"[{}#]");
    let fn_slice = slice(clean, signature, part.end);
    let body_with_open = slice(clean, part.opening, part.end);
    let mut result = vec![];
    for hit in if_re.find_all(body) {
        let start = part.opening + 1 + hit[0].unwrap();
        let opening = part.opening + hit[1].unwrap();
        let Some(end) = close(clean, opening, '(', ')') else { continue };
        if brace_re.match_at(slice(clean, end, part.end), 0).is_none() {
            continue;
        }
        let prev = rstrip(slice(clean, part.opening + 1, start));
        if let Some(&c) = prev.last() {
            if !matches!(c, ';' | '{' | '}') {
                continue;
            }
        }
        let condition = slice(clean, opening + 1, end - 1);
        if bad_cond_re.search(condition, 0).is_some() {
            continue;
        }
        for (kind, symbol) in &symbols {
            let esc_sym = escape(symbol);
            let sym_in_dir = rx(&[&cs(r"\b"), &esc_sym, &cs(r"\b")], 0);
            if macros.contains(symbol) || sym_in_dir.search(&directives, 0).is_some() {
                continue;
            }
            let shadow = rx(
                &[
                    &cs(r"\b(?:(?:const|volatile|static|struct|unsigned|signed|long|short)\s+)*"),
                    &cs(IDENT),
                    &cs(r"\s*(?:\*\s*|\s+)"),
                    &esc_sym,
                    &cs(r"\s*(?:[;=,\[)]|$)"),
                ],
                0,
            );
            let multi_decl = rx(
                &[
                    &cs(r"\b(?:(?:const|volatile|static|unsigned|signed|long|short)\s+)*"),
                    &cs(IDENT),
                    &cs(r"\s+[^;{}()]*,\s*\**\s*"),
                    &esc_sym,
                    &cs(r"\s*(?:[;=,\[])"),
                ],
                0,
            );
            if shadow.search(fn_slice, 0).is_some() || multi_decl.search(body_with_open, 0).is_some() {
                continue;
            }
            let use_re = rx(&[&cs(r"(?<![\w.>])"), &esc_sym, &cs(r"\b")], 0);
            let uses = use_re.find_all(condition);
            if uses.len() < 2 {
                continue;
            }
            let write_or_addr = rx(
                &[
                    &cs(r"(?<!&)\&(?!&)\s*\(*\s*"),
                    &esc_sym,
                    &cs(r"\b|(?<![\w.>])"),
                    &esc_sym,
                    &cs(r"\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+\-*/%&|^])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b"),
                    &esc_sym,
                    &cs(r"\b"),
                ],
                0,
            );
            if write_or_addr.search(condition, 0).is_some() {
                continue;
            }
            let decl_at = (find_char(clean, '\n', part.opening) + 1) as usize;
            if decl_at == 0 {
                continue;
            }
            let line_start = (rfind_char(source, '\n', start) + 1) as usize;
            let indent: Text = source[line_start..start]
                .iter()
                .take_while(|&&c| c == ' ' || c == '\t')
                .copied()
                .collect();

            let mut decl_ins = cs("    ");
            decl_ins.extend_from_slice(kind);
            decl_ins.extend_from_slice(&cs(" *"));
            decl_ins.extend_from_slice(&pointer);
            decl_ins.extend_from_slice(&cs(";\n"));

            let mut assign_ins = pointer.clone();
            assign_ins.extend_from_slice(&cs(" = &"));
            assign_ins.extend_from_slice(symbol);
            assign_ins.extend_from_slice(&cs(";\n"));
            assign_ins.extend_from_slice(&indent);

            let mut deref = cs("(*");
            deref.extend_from_slice(&pointer);
            deref.push(')');

            let mut edits: Vec<Edit> = vec![
                (decl_at, decl_at, decl_ins),
                (start, start, assign_ins),
            ];
            for u in uses {
                edits.push((opening + 1 + u[0].unwrap(), opening + 1 + u[1].unwrap(), deref.clone()));
            }
            result.push((FAMILY.to_string(), edit(source, &edits)));
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_global_address.variants" => {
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
