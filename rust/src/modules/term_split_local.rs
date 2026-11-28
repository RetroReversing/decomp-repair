//! term_split_local.py: `dst = a +/- K +/- G;` written as two statements through a new local.
use super::fmt::*;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::cs;
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "term_split_local";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let extern_re = re_m(&format!(
        r"^[ \t]*extern\s+((?:(?:unsigned|signed|const|volatile)\s+)*(?:[su](?:8|16|32)|char|short|int|long))\s+({ID})\s*;"
    ));
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(slice(clean, 0, part.opening));
    let mut kinds: Vec<(Text, Text)> = vec![];
    for m in extern_re.find_all(&text) {
        let (kind, glob) = (group(&text, &m, 1).to_vec(), group(&text, &m, 2).to_vec());
        match kinds.iter_mut().find(|(g, _)| *g == glob) {
            Some(e) => e.1 = kind,
            None => kinds.push((glob, kind)),
        }
    }
    if kinds.is_empty() {
        return vec![];
    }
    let used: HashSet<Text> = re(ID)
        .find_all(slice(clean, part.opening, part.end))
        .iter()
        .map(|m| slice(clean, part.opening, part.end)[m[0].unwrap()..m[1].unwrap()].to_vec())
        .collect();
    let sum = re_m(&format!(
        r"^([ \t]*)({ID})[ \t]*=[ \t]*({ID})[ \t]*([+-])[ \t]*({NUM})[ \t]*([+-])[ \t]*({ID})[ \t]*;[ \t]*$"
    ));
    let kind_of = |g: &[char]| kinds.iter().find(|(n, _)| n == g).map(|(_, k)| k.clone());
    let sites: Vec<Vec<Option<usize>>> = finditer(&sum, clean, part.opening + 1, part.end)
        .into_iter()
        .filter(|h| {
            let (g, a, dst) = (group(clean, h, 7), group(clean, h, 3), group(clean, h, 2));
            kind_of(g).is_some() && g != a && g != dst && a != dst
        })
        .collect();
    if sites.is_empty() {
        return vec![];
    }
    let (mut names, mut counter): (Vec<Text>, usize) = (vec![], 0);
    while names.len() < sites.len() {
        while used.contains(&cs(&format!("term{counter}"))) {
            counter += 1;
        }
        names.push(cs(&format!("term{counter}")));
        counter += 1;
    }
    let build = |chosen: &[(&Vec<Option<usize>>, &Text)]| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for (h, local) in chosen {
            let g = |k: usize| group(clean, h, k);
            let mut t: Text = vec![];
            for p in [g(1), local.as_slice(), &cs(" = "), g(3), &cs(" "), g(4), &cs(" "), g(5), &cs(";\n"), g(1), g(2), &cs(" = "), local.as_slice(), &cs(" "), g(6), &cs(" "), g(7), &cs(";")] {
                t.extend_from_slice(p);
            }
            edits.push((h[0].unwrap(), h[1].unwrap(), t));
        }
        let mut decls: Text = vec![];
        for (h, local) in chosen {
            decls.extend(cs("\n    "));
            decls.extend(kind_of(group(clean, h, 7)).unwrap());
            decls.push(' ');
            decls.extend_from_slice(local);
            decls.push(';');
        }
        edits.push((part.opening + 1, part.opening + 1, decls));
        edit(source, &edits)
    };
    let mut out: Vec<(String, Text)> = vec![];
    for (h, l) in sites.iter().zip(&names) {
        out.push((FAMILY.to_string(), build(&[(h, l)])));
    }
    if sites.len() > 1 {
        let all: Vec<_> = sites.iter().zip(&names).collect();
        out.insert(0, (FAMILY.to_string(), build(&all)));
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for o in out {
        if !seen.contains(&o) {
            seen.push(o);
        }
    }
    seen.truncate(LIMIT);
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "term_split_local.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
