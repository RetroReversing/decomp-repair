//! float_cube_square_stage.py: stage the square in `dst = src * src * src;` through a fresh float local.
//!
//! `asm` and `header` may be Python `None` (the dispatch maps `none` to empty text, which every use treats alike).
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, IDENT};
use super::escape;

type Text = Vec<char>;

const FAMILY: &str = "float_cube_square_stage";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `variants(source, name, asm, header='')`: at most 8 `(family, child)` pairs.
pub fn variants(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Vec<(String, Text)> {
    if re(r"\bmul\.s\b").find_all(asm).len() < 2 {
        return vec![];
    }
    let part = view(source, name);
    let span_ = find(source, name);
    let mut macros: Text = source.to_vec();
    macros.push('\n');
    macros.extend_from_slice(header);
    let (Some(part), Some(span_)) = (part, span_) else { return vec![] };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(slice(&part.clean, span_.0, part.end), 0).is_some() {
        return vec![];
    }
    if re(r"\btypedef\b[^;]*\bvolatile\b[^;]*\bf32\s*;|(?m:^\s*#\s*(?:define|undef)\s+f32\b)").search(&macros, 0).is_some() {
        return vec![];
    }
    let mut fresh = "repair_float_square".to_string();
    while re(&format!(r"\b{fresh}\b")).search(&macros, 0).is_some() {
        fresh.push('_');
    }
    let cube = re(&format!(
        r"(?m)^(?P<pad>[ \t]*)(?P<dst>{IDENT})\s*=\s*(?P<src>{IDENT})\s*\*\s*(?P=src)\s*\*\s*(?P=src)\s*;"
    ));
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&cube, clean, part.opening + 1, part.end) {
        let (pad, dst, src) = (group(clean, &hit, 1), group(clean, &hit, 2), group(clean, &hit, 3));
        if src == dst {
            continue;
        }
        let names = [src, dst];
        let in_body = slice(clean, part.opening, part.end);
        let in_func = slice(clean, span_.0, part.end);
        let bad_a = names.iter().any(|n| {
            let e = esc(n);
            re_m(&format!(r"^\s*f32\s+{e}\s*;")).find_all(in_body).len() != 1
                || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+[^\n]*\b{e}\b")).search(&macros, 0).is_some()
        });
        if bad_a {
            continue;
        }
        let bad_b = names.iter().any(|n| {
            let e = esc(n);
            re_m(&format!(r"(?:^|[;{{}}])\s*[A-Za-z_]\w*(?:[ \t]+[A-Za-z_]\w*)?[ \t]+\**\s*{e}\s*(?=[;=,\[])")).find_all(in_func).len() != 1
                || re(&format!(r"(?:\.|->)\s*{e}\b")).search(in_func, 0).is_some()
        });
        if bad_b {
            continue;
        }
        let f = chars(&fresh);
        let mut text: Text = pad.to_vec();
        for piece in [&f[..], &chars(" = ")[..], src, &chars(" * ")[..], src, &chars(";\n")[..], pad, dst, &chars(" = ")[..], &f[..], &chars(" * ")[..], src, &[';'][..]] {
            text.extend_from_slice(piece);
        }
        let (h0, h1) = span(&hit, 0);
        let decl = chars(&format!("\n    f32 {fresh};"));
        out.push((FAMILY.to_string(), edit(source, &[(part.opening + 1, part.opening + 1, decl), (h0, h1, text)])));
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: Option<&&str>| match x {
        Some(&"none") | None => vec![],
        Some(x) => text(x),
    };
    match name {
        "float_cube_square_stage.variants" => Some(list(
            &variants(&text(a[0]), &text(a[1]), &opt_text(a.get(2)), &opt_text(a.get(3))),
            |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]),
        )),
        _ => None,
    }
}
