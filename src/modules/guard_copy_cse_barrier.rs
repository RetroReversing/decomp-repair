//! guard_copy_cse_barrier.py: a guard's value copied into a variable of its own and the original reassigned, so cse
//! keeps the copy. Texts are `&[char]`, every index a code-point offset.
use super::csource::{rfind_char, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::cs;

const FAMILY: &str = "guard_copy_cse_barrier";
const LIMIT: usize = 8;
const SUFFIX: &str = "_gc";

type Text = Vec<char>;

fn s(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let guard = re(&format!(r"\bif\s*\(\s*(?P<var>{IDENT})\s*(?:!=\s*(?:NULL|0)\s*)?\)\s*{{"));
    let gv = guard.names["var"];
    let mut result: Vec<(String, Text)> = vec![];
    for hit in finditer(&guard, clean, part.opening, part.end) {
        let var = group(clean, &hit, gv).to_vec();
        let v = s(&var);
        let (hs, he) = span(&hit, 0);
        let mut copy = var.clone();
        copy.extend(cs(SUFFIX));
        if v.ends_with(SUFFIX) || clean.windows(copy.len()).any(|w| w == &copy[..]) { continue; }
        let decl_rx = re_m(&format!(r"^[ \t]*(?P<type>[A-Za-z_][\w ]*?)\s*(?P<star>\*?)\s*\b{v}\s*;[ \t]*$"));
        let region = slice(clean, part.opening, hs);
        let Some(declaration) = decl_rx.search(region, 0) else { continue };
        let ty = group(region, &declaration, decl_rx.names["type"]).to_vec();
        let star = group(region, &declaration, decl_rx.names["star"]).to_vec();
        if re(r"\b(?:struct|union|volatile|register)\b").search(&ty, 0).is_some() { continue; }
        let decl_end = declaration[1].unwrap();
        let opening = he - 1;
        let Some(end) = close(clean, opening, '{', '}').filter(|&e| e != 0) else { continue };
        let inside = slice(clean, opening + 1, end - 1);
        let word = re(&format!(r"\b{v}\b"));
        if word.find_all(inside).len() < 2
            || re(&format!(r"(?&)\s*{v}\b|\b(?:goto|return)\b|\b{IDENT}\s*:(?!:)")).search(inside, 0).is_some() { continue; }
        if word.search(slice(clean, end, part.end), 0).is_some() { continue; }
        let before = slice(clean, part.opening + 1, hs);
        let assign = re(r"\s*=(?!=)");
        let reads = word.find_all(before).into_iter()
            .any(|m| m[0].unwrap() + 1 >= decl_end && assign.match_at(&before[m[1].unwrap()..], 0).is_none());
        if reads { continue; }
        let line = rfind_char(source, '\n', hs) + 1;
        let lead: Text = source[line as usize..hs].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut indent = lead;
        indent.extend(cs("    "));
        let zero = if star.is_empty() { "0" } else { "NULL" };
        let body = sub(&word, slice(source, opening + 1, end - 1), &copy);
        let mut head: Text = cs("\n");
        head.extend_from_slice(&indent);
        head.extend_from_slice(&copy);
        head.extend(cs(" = "));
        head.extend_from_slice(&var);
        head.extend(cs(";\n"));
        head.extend_from_slice(&indent);
        head.extend_from_slice(&var);
        head.extend(cs(&format!(" = {zero};")));
        head.extend_from_slice(&body);
        let mut decl: Text = cs("\n    ");
        decl.extend_from_slice(super::csource::strip(&ty));
        decl.push(' ');
        decl.extend_from_slice(&star);
        decl.extend_from_slice(&copy);
        decl.push(';');
        let at = part.opening + decl_end;
        result.push((FAMILY.to_string(), edit(source, &[(opening + 1, end - 1, head), (at, at, decl)])));
        if result.len() >= LIMIT { break; }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_copy_cse_barrier.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s_(&cs(f)), s_(t)]))),
        _ => None,
    }
}
use super::fmt::s as s_;
