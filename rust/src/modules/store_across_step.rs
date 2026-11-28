//! store_across_step.py: a pointer's step moved across the store beside it: `p++; *p = v;` and `p[1] = v; p++;` store
//! the same bytes. Offered both ways, one site at a time and all sites at once (at most `LIMIT` proposals).
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, lstrip, re, span};

const FAMILY: &str = "store_across_step";
const LIMIT: usize = 8;

type Text = Vec<char>;
type Site = (usize, usize, Text);

/// `_safe(value, pointer)`: the value names no call and does not read the pointer.
fn safe(value: &[char], pointer: &[char]) -> bool {
    let p: String = super::escape(pointer).iter().collect();
    re(r"\b(?!sizeof\b)[A-Za-z_]\w*[ \t]*\(").search(value, 0).is_none() && re(&format!(r"(?<![\w.>]){p}\b")).search(value, 0).is_none()
}

fn strip_chars<'a>(t: &'a [char], c: char) -> &'a [char] {
    let mut a = 0;
    while a < t.len() && t[a] == c {
        a += 1;
    }
    &t[a..]
}

/// `_sites(source, clean, start, end)`: both generators, in order.
fn sites(source: &[char], clean: &[char], start: usize, end: usize) -> Vec<Site> {
    let mut out: Vec<Site> = vec![];
    let first = re(r"(?<![\w.>])(?:\+\+)?[A-Za-z_]\w*(?:\+\+|[ \t]*\+=[ \t]*1)?;[ \t\n]*\*[ \t]*[A-Za-z_]\w*[ \t]*=(?!=)[^;{}\n]*;");
    let pre = re(r"(?<![\w.>])(?:([A-Za-z_]\w*)(?:\+\+|[ \t]*\+=[ \t]*1)|\+\+([A-Za-z_]\w*));$");
    for hit in finditer(&first, clean, 0, end) {
        let (hs, he) = span(&hit, 0);
        if hs <= start {
            continue;
        }
        let whole = &clean[hs..he];
        let cut = whole.iter().position(|&c| c == ';').unwrap();
        let step = &whole[..cut];
        let store = &whole[cut + 1..];
        let mut probe: Text = step.to_vec();
        probe.push(';');
        let Some(m) = pre.match_at(&probe, 0) else { continue };
        let pointer: Text = match m[2] {
            Some(a) => probe[a..m[3].unwrap()].to_vec(),
            None => probe[m[4].unwrap()..m[5].unwrap()].to_vec(),
        };
        let trimmed = rstrip_semi(store);
        let eq = trimmed.iter().position(|&c| c == '=');
        let (left, value) = match eq {
            Some(i) => (&trimmed[..i], &trimmed[i + 1..]),
            None => (trimmed, &trimmed[trimmed.len()..]),
        };
        let value = strip(value);
        if pointer.is_empty() || strip(strip_chars(strip(left), '*')) != &pointer[..] || !safe(value, &pointer) {
            continue;
        }
        let gap = &store[..store.len() - lstrip(store).len()];
        let raw = &source[hs..he];
        let eq0 = raw.iter().position(|&c| c == '=').unwrap();
        let original = strip(rstrip_semi(&raw[eq0 + 1..]));
        let mut text: Text = pointer.clone();
        text.extend("[1] = ".chars());
        text.extend_from_slice(original);
        text.push(';');
        text.extend_from_slice(gap);
        text.extend_from_slice(&pointer);
        text.extend("++;".chars());
        out.push((hs, he, text));
    }
    let after = re(r"(?<![\w.>])([A-Za-z_]\w*)\[1\][ \t]*=[ \t]*((?:(?!\+\+|--)[^;{}=\n])+);([ \t\n]*)(?:\1\+\+|\+\+\1|\1[ \t]*\+=[ \t]*1);");
    for hit in finditer(&after, clean, start + 1, end) {
        let pointer = group(clean, &hit, 1);
        if safe(group(clean, &hit, 2), pointer) {
            let (vs, ve) = span(&hit, 2);
            let value = strip(&source[vs..ve]);
            let mut text: Text = pointer.to_vec();
            text.extend("++;".chars());
            text.extend_from_slice(group(clean, &hit, 3));
            text.push('*');
            text.extend_from_slice(pointer);
            text.extend(" = ".chars());
            text.extend_from_slice(value);
            text.push(';');
            out.push((hit[0].unwrap(), hit[1].unwrap(), text));
        }
    }
    out
}

/// `text.rstrip(';')`.
fn rstrip_semi(t: &[char]) -> &[char] {
    let mut e = t.len();
    while e > 0 && t[e - 1] == ';' {
        e -= 1;
    }
    &t[..e]
}

/// `variants(source, name)`: one step moved across its store, then every such site together.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let found = sites(source, &part.clean, part.opening, part.end);
    let mut out: Vec<Text> = found.iter().map(|s| edit(source, &[s.clone()])).collect();
    if found.len() > 1 {
        out.push(edit(source, &found));
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_across_step.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
