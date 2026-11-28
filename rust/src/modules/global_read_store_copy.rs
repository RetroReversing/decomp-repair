//! global_read_store_copy.py: a local read from a global, the global updated from it, and the copy into the local made after the store.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "global_read_store_copy";
const INTEGER: &str = r"(?:(?:unsigned|signed)\s+)?(?:char|short|int|long)|[su](?:8|16|32)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = close(&clean, opening, '{', '}').unwrap_or(sp.1);
    let region = slice(&clean, opening, end);
    if re_m(r"\b(?:asm|__asm__)\b|^\s*#").search(region, 0).is_some() {
        return vec![];
    }
    let pair = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<v>{IDENT})[ \t]*=[ \t]*(?P<g>{IDENT})[ \t]*;[ \t]*\n(?P=indent)(?P=g)[ \t]*=[ \t]*(?P<expr>[^;\n]*\b(?P=v)\b[^;\n]*);[ \t]*\n"
    ));
    let mut result = vec![];
    for m in finditer(&pair, &clean, opening, end) {
        let (var, glob) = (group(&clean, &m, 2).to_vec(), group(&clean, &m, 3).to_vec());
        let (v, g) = (esc(&var), esc(&glob));
        let Some(decl) = re_m(&format!(r"^([ \t]*)({INTEGER})[ \t]+{v}[ \t]*;[ \t]*\n")).search(region, 0) else { continue };
        if re_m(&format!(r"^[ \t]*[\w ]+[ \t*]+{g}\b[^;(]*;")).search(region, 0).is_some() {
            continue; // (the local must be declared here, the global must not be)
        }
        let sets = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)")).find_all(region).len();
        if sets < 2 || re(&format!(r"(?<![\w.>])&\s*{v}\b")).search(region, 0).is_some() {
            continue;
        }
        let mut temp = var.clone();
        temp.extend(cs("_read"));
        if re(&format!(r"\b{}\b", esc(&temp))).search(source, 0).is_some() {
            continue;
        }
        let indent = group(&clean, &m, 1);
        let expr_src = group(&clean, &m, 4);
        let mut expr: Text = vec![];
        let mut at = 0;
        for h in re(&format!(r"(?<![\w.>]){v}\b")).find_all(expr_src) {
            expr.extend_from_slice(&expr_src[at..h[0].unwrap()]);
            expr.extend_from_slice(&temp);
            at = h[1].unwrap();
        }
        expr.extend_from_slice(&expr_src[at..]);
        let mut text: Text = vec![];
        for part in [indent, &temp, &cs(" = "), &glob, &cs(";\n"), indent, &glob, &cs(" = "), &expr, &cs(";\n"), indent, &var, &cs(" = "), &temp, &cs(";\n")] {
            text.extend_from_slice(part);
        }
        let mut declare: Text = group(region, &decl, 1).to_vec();
        declare.extend_from_slice(group(region, &decl, 2));
        declare.push(' ');
        declare.extend_from_slice(&temp);
        declare.extend(cs(";\n"));
        let at = opening + span(&decl, 0).1;
        result.push((cs(FAMILY), edit(source, &[(m[0].unwrap(), m[1].unwrap(), text), (at, at, declare)])));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "global_read_store_copy.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
