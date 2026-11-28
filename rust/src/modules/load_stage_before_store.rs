//! load_stage_before_store.py: a load that follows a store in the source, read into a local before the store.
use super::csource::{blank, find, find_char, rfind_char, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

const LIMIT: usize = 8;
const FAMILIES: [&str; 2] = ["guarded_flag_load_stage", "global_pointer_load_stage"];

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn finditer(re: &Regex, t: &[char], lo: usize, hi: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..hi.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], lo, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        adv = c[0] == c[1];
        pos = c[1].unwrap();
        out.push(c);
    }
    out
}

fn contains(t: &[char], sub: &[char]) -> bool {
    sub.is_empty() || t.windows(sub.len()).any(|w| w == sub)
}

fn replace_all(t: &[char], from: &[char], to: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !from.is_empty() && t[i..].starts_with(from) {
            out.extend_from_slice(to);
            i += from.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn replace_first(t: &[char], from: &[char], to: &[char]) -> Text {
    match t.windows(from.len()).position(|w| w == from) {
        Some(p) => cat(&[&t[..p], to, &t[p + from.len()..]]),
        None => t.to_vec(),
    }
}

/// `_declared`: the type of `extern T *name;` in the source or the header, whitespace-normalised.
fn declared(source: &[char], header: &[char], name: &[char]) -> Option<Text> {
    let re = rx(&[&cs(r"\bextern\s+([A-Za-z_][\w\s]*?)\s*\*\s*"), &escape(name), &cs(r"\s*;")], 0);
    for t in [source, header] {
        let b = blank(t);
        if let Some(m) = re.search(&b, 0) {
            let ty = g(&b, &m, 1);
            let words: Vec<&[char]> = ty.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).collect();
            return Some(words.join(&' '));
        }
    }
    None
}

/// The match of a store to memory on the line just above `at`: (start, end, indent, whole text).
fn store_above(clean: &[char], at: usize, source: &[char], header: &[char]) -> Option<(usize, usize, Text, Text)> {
    let start = (rfind_char(clean, '\n', at.saturating_sub(1)) + 1) as usize;
    let st = rx(&[&cs(r"^([ \t]*)([^\n;{}=]*[^=!<>\s])[ \t]*=(?!=)[^\n;]*;[ \t]*\n")], MULTILINE);
    let m = st.match_at(clean, start)?;
    let (ms, me) = (m[0].unwrap(), m[1].unwrap());
    let whole = &clean[ms..me];
    if me != at || rx(&[&cs(r"[ \t]*(?:if|for|while|else|return|case|switch|do|goto)\b")], 0).match_at(whole, 0).is_some() {
        return None;
    }
    let lhs = strip(g(clean, &m, 2));
    let id = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    if id.match_at(lhs, 0).is_some_and(|x| x[1] == Some(lhs.len())) {
        let mut both = blank(source);
        both.extend(blank(header));
        let ext = rx(&[&cs(r"\bextern\b[^;]*\b"), &escape(lhs), &cs(r"\b")], 0);
        ext.search(&both, 0)?;
    } else if rx(&[&cs(r"[\[\]*(.]|->")], 0).search(lhs, 0).is_none()
        || rx(&[&cs(r"(?:register\s+|unsigned\s+|signed\s+|[usf](?:8|16|32|64)\s+|int\s+|long\s+)")], 0).match_at(lhs, 0).is_some()
    {
        return None;
    }
    Some((ms, me, g(clean, &m, 1).to_vec(), whole.to_vec()))
}

/// `header` is `None` for Python's `header=None`.
pub fn variants(source: &[char], name: &[char], header: Option<&[char]>) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let o = find_char(&clean[..hi], '{', span.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let end = span.1;
    let header: &[char] = header.unwrap_or(&[]);
    let mut result: Vec<(Text, Text)> = vec![];
    let guarded = rx(
        &[&cs(r"^([ \t]*)if[ \t]*\(([^\n;{}]+)\)[ \t]*([A-Za-z_]\w*)\[\2\][ \t]*=[^\n;]*;[ \t]*\n")],
        MULTILINE,
    );
    for hit in finditer(&guarded, &clean, opening + 1, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let Some((ss, _se, sindent, swhole)) = store_above(&clean, hs, source, header) else { continue };
        let read = g(&clean, &hit, 2);
        if contains(&swhole, strip(read)) {
            continue;
        }
        let new = replace_all(&source[hs..he], read, &cs("staged"));
        let text = cat(&[
            &source[..ss],
            &sindent,
            &cs("s32 staged = "),
            strip(read),
            &cs(";\n"),
            &source[ss..hs],
            &new,
            &source[he..],
        ]);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILIES[0]), text));
        }
    }
    let call = rx(
        &[&cs(r"^([ \t]*)([A-Za-z_]\w*)\(([^\n;]*?)\*([A-Za-z_]\w*)\b([^\n;]*)\);[ \t]*\n")],
        MULTILINE,
    );
    for hit in finditer(&call, &clean, opening + 1, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let store = store_above(&clean, hs, source, header);
        let gl = g(&clean, &hit, 4);
        let kind = declared(source, header, gl);
        let (Some((ss, _se, _sin, swhole)), Some(kind)) = (store, kind) else { continue };
        if kind.is_empty() || contains(&swhole, gl) {
            continue;
        }
        let local = cs("probe");
        let e = end.min(clean.len());
        if rx(&[&cs(r"\bprobe\b")], 0).search(&clean[opening..e], 0).is_some() {
            continue;
        }
        let from = cat(&[&cs("*"), gl]);
        let to = cat(&[&cs("*"), &local]);
        let callt = replace_first(&source[hs..he], &from, &to);
        let indent = g(&clean, &hit, 1);
        let text = cat(&[
            &source[..ss],
            indent,
            &cs("{\n"),
            indent,
            &kind,
            &cs(" *"),
            &local,
            &cs(" = "),
            gl,
            &cs(";\n"),
            &source[ss..hs],
            &callt,
            indent,
            &cs("}\n"),
            &source[he..],
        ]);
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILIES[1]), text));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "load_stage_before_store.variants" => {
            let header = if a[2] == "none" { None } else { Some(text(a[2])) };
            Some(list(&variants(&text(a[0]), &text(a[1]), header.as_deref()), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
