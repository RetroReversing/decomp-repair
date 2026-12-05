//! constant_initializer_staging.py: separate declaration order from evaluation order for adjacent scalar literal
//! initializers (`staged`), and inline an unchanged literal local (`inlined`). Both answer source texts.
//! `arch` is `None` or a string, as in Python (anything but a known architecture makes `integer_abi.scalar` answer `None`).
use super::cs;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, refs, view, Decl, IDENT, INTEGER, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, rstrip, slice, span};

type Text = Vec<char>;

const LIMIT: usize = 4;

fn join(a: &[char], b: &[char], c: &[char]) -> Text {
    let mut t = a.to_vec();
    t.extend_from_slice(b);
    t.extend_from_slice(c);
    t
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is32(v: Option<(u32, bool)>) -> bool {
    matches!(v, Some((32, _)))
}
fn prefix_ok(clean: &[char], at: usize) -> bool {
    match rstrip(slice(clean, 0, at)).last() {
        Some(c) => ";{}".contains(*c),
        None => true,
    }
}
fn decl_re() -> crate::pyre::Regex {
    re(&format!(r"\b({INTEGER})\s+({IDENT})\s*=\s*({NUMBER})\s*;"))
}
fn declared_once(body: &[char], name: &str) -> bool {
    re(&format!(r"\b{INTEGER}\s+\**\s*{name}\s*(?=[;=,\[])")).find_all(body).len() == 1
}
fn defined(context: &[char], name: &str) -> bool {
    re_m(&format!(r"^\s*#\s*define[^\n]*\b{name}\b")).search(context, 0).is_some()
}

/// `staged(source, name, header='', arch='')`.
pub fn staged(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let context = join(header, &cs("\n"), source);
    if re(r"\b(?:__LINE__|__COUNTER__)\b").search(&context, 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let decls = finditer(&decl_re(), clean, part.opening + 1, part.end - 1);
    let mut result = vec![];
    for pair in decls.windows(2) {
        let (first, second) = (&pair[0], &pair[1]);
        let (f_s, f_e) = span(first, 0);
        let (s_s, s_e) = span(second, 0);
        if !super::csource::strip(slice(clean, f_e, s_s)).is_empty() {
            continue;
        }
        if !prefix_ok(clean, f_s) {
            continue;
        }
        let (f_name, s_name) = (group(clean, first, 2), group(clean, second, 2));
        if f_name == s_name {
            continue;
        }
        if [first, second].iter().any(|d| !is32(scalar(group(clean, d, 1), &context, arch, &[]))) {
            continue;
        }
        let body = part.body();
        if [f_name, s_name].iter().any(|n| re(&format!(r"(?<!&)&(?!&)\s*\(*\s*{}\b", st(n))).search(body, 0).is_some()) {
            continue;
        }
        if [f_name, s_name].iter().any(|n| !declared_once(body, &st(n))) {
            continue;
        }
        if [f_name, s_name].iter().any(|n| defined(&context, &st(n))) {
            continue;
        }
        let mut hoist = group(clean, second, 1).to_vec();
        hoist.push(' ');
        hoist.extend_from_slice(s_name);
        hoist.extend(cs(";\n "));
        let mut assign = s_name.to_vec();
        assign.extend(cs(" = "));
        assign.extend_from_slice(group(clean, second, 3));
        assign.push(';');
        result.push(edit(source, &[(f_s, f_s, hoist), (s_s, s_e, assign)]));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

/// `inlined(source, name, header='', arch='')`.
pub fn inlined(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = join(header, &cs("\n"), source);
    let mut result = vec![];
    for m in finditer(&decl_re(), clean, part.opening + 1, part.end - 1) {
        let (d_s, d_e) = span(&m, 0);
        let variable = st(group(clean, &m, 2));
        if !prefix_ok(clean, d_s) {
            continue;
        }
        if !is32(scalar(group(clean, &m, 1), &context, arch, &[])) {
            continue;
        }
        if !declared_once(part.body(), &variable) || defined(&context, &variable) {
            continue;
        }
        let decl = Decl { start: d_s, end: d_e, type_span: span(&m, 1), name_span: span(&m, 2) };
        let uses = refs(&part, &decl);
        if uses.is_empty() || uses.len() > 8 || uses.iter().any(|u| u.0 < d_e) {
            continue;
        }
        let tail = slice(clean, d_e, part.end - 1);
        let v = &variable;
        if re(&format!(
            r"(?<!&)&(?!&)\s*\(*\s*{v}\b|\b{v}\s*\)*\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*\(*\s*\b{v}\b"
        ))
        .search(tail, 0)
        .is_some()
        {
            continue;
        }
        let replacement = cs(&format!("(({})({}))", st(group(clean, &m, 1)), st(group(clean, &m, 3))));
        // Keep physical newlines: removing a declaration must not change __LINE__ elsewhere.
        let blank: Text = source[d_s..d_e].iter().map(|&c| if c == '\n' { '\n' } else { ' ' }).collect();
        let mut edits = vec![(d_s, d_e, blank)];
        edits.extend(uses.iter().map(|&(s, e)| (s, e, replacement.clone())));
        result.push(edit(source, &edits));
        if result.len() >= LIMIT {
            break;
        }
    }
    result
}

/// `variants(source, name, header='', arch='')`.
pub fn variants(source: &[char], name: &[char], header: &[char], arch: Option<&[char]>) -> Vec<Text> {
    let mut all = inlined(source, name, header, arch);
    all.extend(staged(source, name, header, arch));
    all.truncate(LIMIT);
    all
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let run = |f: fn(&[char], &[char], &[char], Option<&[char]>) -> Vec<Text>| {
        let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
        let r = f(&text(a[0]), &text(a[1]), &text(a[2]), arch.as_deref());
        list(&r, |t| s(t))
    };
    match name {
        "constant_initializer_staging.staged" => Some(run(staged)),
        "constant_initializer_staging.inlined" => Some(run(inlined)),
        "constant_initializer_staging.variants" => Some(run(variants)),
        _ => None,
    }
}
