//! argument_loop_split.py: a loop variable that is also a call's argument gets its own local, so it stops preferring
//! the argument register. Texts are `&[char]`, every index a code-point offset.
use super::csource::sub;
use super::integer_repair_support::{decl_regex, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span};
use super::{cs, escape};

const FAMILY: &str = "argument_loop_split";

type Text = Vec<char>;

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__|volatile)\b").search(part.body(), 0).is_some() { return vec![]; }
    let (clean, mut found) = (&part.clean, vec![]);
    let decls = finditer(&decl_regex(), clean, part.opening + 1, part.end);
    for decl in decls {
        let variable = group(clean, &decl, 2).to_vec();
        let ty = group(clean, &decl, 1).to_vec();
        let mut split = variable.clone();
        split.extend(cs("_arg"));
        if clean.windows(split.len()).any(|w| w == &split[..]) { continue; }
        let v = esc(&variable);
        let loops = re(&format!(r"while\s*\(\s*\(\s*{v}\s*=[^{{}};]*\)[^{{}};]*\)\s*{{([^{{}}]*)}}"));
        let argument = re(&format!(r"\b{IDENT}\s*\((?:[^;(),]*,)*\s*{v}\s*[,)]"));
        let word = re(&format!(r"(?<![\w.>]){v}\b"));
        let mut edits = vec![];
        for hit in finditer(&loops, clean, part.opening + 1, part.end) {
            let (hs, he) = span(&hit, 0);
            let outside = word.find_all(slice(clean, part.opening, part.end)).len() as i64 - word.find_all(&clean[hs..he]).len() as i64;
            if argument.search(group(clean, &hit, 1), 0).is_none() || outside < 2 { continue; }
            let text = sub(&word, &source[hs..he], &split);
            edits.push((hs, he, text));
        }
        if !edits.is_empty() {
            let at = source[decl[1].unwrap()..].iter().position(|&c| c == '\n').map_or(0, |p| decl[1].unwrap() + p + 1);
            let line = source[..decl[0].unwrap()].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let indent: Text = source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut ins = indent;
            ins.extend_from_slice(&ty);
            ins.push(' ');
            ins.extend_from_slice(&split);
            ins.extend(cs(";\n"));
            edits.push((at, at, ins));
            found.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    found
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_loop_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
