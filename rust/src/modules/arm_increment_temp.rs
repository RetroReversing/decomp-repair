//! arm_increment_temp.py: a cursor's incremented value written through one temporary shared by every arm that stores it.
use super::csource::splitlines_keep;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, span};
use super::{escape, pattern_repairs::Edit};

type Text = Vec<char>;

const FAMILY: &str = "arm_increment_temp";
const NAME: &str = "cursor_next";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn pointer_type(clean: &[char], ptr: &[char]) -> Option<Text> {
    let p: String = escape(ptr).iter().collect();
    let found = re_m(&format!(r"^[ \t]*((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*{p}[ \t]*;")).search(clean, 0)?;
    let ty = group(clean, &found, 1);
    let stars_at = ty.iter().position(|&c| c == '*').unwrap();
    let stars = &ty[stars_at..];
    let mut base = &ty[..stars_at];
    while let Some((l, r)) = base.split_last() {
        if l.is_whitespace() || *l == '\u{1c}' || *l == '\u{1d}' || *l == '\u{1e}' || *l == '\u{1f}' || *l == '\u{85}' {
            base = r;
        } else {
            break;
        }
    }
    // collapse runs of blanks and tabs
    let mut out: Text = vec![];
    for &c in base {
        if (c == ' ' || c == '\t') && matches!(out.last(), Some(' ')) {
            continue;
        }
        out.push(if c == '\t' { ' ' } else { c });
    }
    out.push(' ');
    out.extend_from_slice(stars);
    Some(out)
}

/// `_after_declarations(clean, part)`: the offset just after the last leading declaration line of the body.
fn after_declarations(part: &View) -> usize {
    let declaration = re(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)+\**[ \t]*{IDENT}(?:\[\d+\])?[ \t]*(?:=[^;()]*)?;[ \t]*$"));
    let (mut position, mut last) = (part.opening + 1, part.opening + 1);
    for line in splitlines_keep(slice(&part.clean, part.opening + 1, part.end)) {
        let text = super::csource::strip(line);
        let mut trimmed = line;
        while let Some((&'\n', r)) = trimmed.split_last() {
            trimmed = r;
        }
        if !text.is_empty() && declaration.match_at(trimmed, 0).is_none() {
            break;
        }
        position += line.len();
        if !text.is_empty() {
            last = position;
        }
    }
    last
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(&format!(r"\b{NAME}\b")).search(source, 0).is_some() {
        return vec![];
    }
    let store = re_m(&format!(r"^([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\+\s*({NUMBER})\s*;[ \t]*$"));
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&store, &part.clean, part.opening, part.end) {
        let key = (group(&part.clean, &hit, 2).to_vec(), group(&part.clean, &hit, 3).to_vec());
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(hit),
            None => groups.push((key, vec![hit])),
        }
    }
    let region = slice(&part.clean, part.opening, part.end);
    for ((glob, ptr), hits) in &groups {
        let g: String = escape(glob).iter().collect();
        let local = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t]+)+\**[ \t]*{g}\b")).search(region, 0).is_some();
        let kind = pointer_type(region, ptr);
        let kind = match kind {
            Some(k) if hits.len() >= 2 && !local => k,
            _ => continue,
        };
        let mut edits: Vec<Edit> = vec![];
        for hit in hits {
            let (a, b) = span(hit, 0);
            let indent = group(&part.clean, hit, 1);
            let mut r: Text = indent.to_vec();
            r.extend(format!("{NAME} = ").chars());
            r.extend_from_slice(ptr);
            r.extend(" + ".chars());
            r.extend_from_slice(group(&part.clean, hit, 4));
            r.extend(";\n".chars());
            r.extend_from_slice(indent);
            r.extend_from_slice(glob);
            r.extend(format!(" = {NAME};").chars());
            edits.push((a, b, r));
        }
        let at = after_declarations(&part);
        let mut decl = chars("    ");
        decl.extend_from_slice(&kind);
        decl.extend(format!("{NAME};\n").chars());
        edits.push((at, at, decl));
        edits.sort();
        return vec![(FAMILY.to_string(), edit(source, &edits))];
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_increment_temp.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
