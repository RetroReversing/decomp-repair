//! cursor_read_after_store.py: a global cursor read ahead of an unrelated store, written after it.
//! `variants(source, name)`: one child per site and one with every site moved (at most `LIMIT`).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span, Edit};
use super::{cs, escape, rx};

const FAMILY: &str = "cursor_read_after_store";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";
const CAST: &str = r"(?:\(\s*[A-Za-z_][\w\s*]*\)\s*)?";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn declared(body: &[char], name: &[char]) -> bool {
    rx(&[&cs(r"(?m)^[ \t]*[A-Za-z_][\w\s*]*\b"), &escape(name), &cs(r"\s*;")], 0).search(body, 0).is_some()
}

fn sites(part: &View, source: &[char]) -> Vec<(usize, usize, usize)> {
    let body = part.body();
    let clean = &part.clean;
    let read = re_m(&format!(r"^(?P<indent>[ \t]*)(?P<p>{ID})\s*=\s*{CAST}(?P<g>{ID})\s*;[ \t]*\n"));
    let store_re = re_m(r"^[ \t]*(?:\*\s*\(|\(\()[^;{}]*?[^=!<>]=(?!=)[^;{}]*;");
    let call = re(r"[\w]\s*\(");
    let mut out = vec![];
    for hit in finditer(&read, clean, part.opening + 1, part.end) {
        let p = group(clean, &hit, 2);
        let g = group(clean, &hit, 3);
        if p == g || !declared(body, p) || declared(body, g) {
            continue;
        }
        let ext = rx(&[&cs(r"\bextern\b[^;(]*\b"), &escape(g), &cs(r"\s*;")], 0);
        if ext.search(source, 0).is_none() {
            continue;
        }
        let mut at = span(&hit, 0).1;
        let bump = rx(&[&cs(r"[ \t]*"), &escape(g), &cs(r"\s*=\s*"), &escape(p), &cs(r"\s*\+[^;{}]*;[ \t]*\n")], 0);
        if let Some(b) = bump.match_at(clean, at) {
            at = b[1].unwrap();
        }
        let Some(store) = store_re.match_at(clean, at) else { continue };
        let (ss, se) = span(&store, 0);
        let text = slice(clean, ss, se);
        let names = rx(&[&cs(r"\b(?:"), &escape(p), &cs("|"), &escape(g), &cs(r")\b")], 0);
        if names.search(text, 0).is_some() || call.search(text, 0).is_some() {
            continue;
        }
        out.push((span(&hit, 0).0, at, se));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let sites = sites(&part, source);
    if sites.is_empty() {
        return vec![];
    }
    let mv = |&(start, mid, end): &(usize, usize, usize)| -> Edit {
        let lead = &source[start..mid];
        let indent: Text = lead.iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect();
        let stmt = super::csource::strip(&source[mid..end]);
        let mut head = lead.to_vec();
        while head.last() == Some(&'\n') {
            head.pop();
        }
        (start, end, join(&[&indent, stmt, &cs("\n"), &head]))
    };
    let mut out: Vec<Text> = sites.iter().map(|s| edit(source, &[mv(s)])).collect();
    if sites.len() > 1 {
        out.push(edit(source, &sites.iter().map(mv).collect::<Vec<_>>()));
    }
    let mut seen: Vec<Text> = vec![];
    for c in out {
        if c != source && !seen.contains(&c) {
            seen.push(c);
        }
    }
    seen.into_iter().take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_read_after_store.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
