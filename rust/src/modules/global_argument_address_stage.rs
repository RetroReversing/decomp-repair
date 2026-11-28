//! global_argument_address_stage.py: a global scalar passed to a call that follows another call: its address taken before the
//! first call (`{ T *global_address = &gG; v = first(x); second(0, *global_address, v, 1); }`).
use super::csource::{blank, find, sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "global_argument_address_stage";
const LIMIT: usize = 6;
const LOCAL: &str = "global_address";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.finditer(pattern, text, pos, endpos)`.
fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while at <= t.len() {
        let Some(c) = re.search_from(t, at, adv) else { break };
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

/// `' '.join(type.split())`.
fn norm(t: &[char]) -> Text {
    let mut words: Vec<&[char]> = vec![];
    let mut i = 0;
    while i < t.len() {
        if py_isspace(t[i]) {
            i += 1;
            continue;
        }
        let a = i;
        while i < t.len() && !py_isspace(t[i]) {
            i += 1;
        }
        words.push(&t[a..i]);
    }
    let mut out = vec![];
    for (k, w) in words.iter().enumerate() {
        if k > 0 {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

fn scalar(source: &[char], header: &[char], name: &[char]) -> Option<Text> {
    let re = rx(&[&cs(r"\bextern\s+(?P<type>[A-Za-z_][\w\s]*?)\s+"), &escape(name), &cs(r"\s*;")], 0);
    for text in [source, header] {
        if let Some(m) = re.search(&blank(text), 0) {
            let b = blank(text);
            let ty = &b[m[2].unwrap()..m[3].unwrap()];
            if !ty.contains(&'*') {
                return Some(norm(ty));
            }
        }
    }
    None
}

/// `variants(source, name, header=None)` (`None` header is the empty text): `[(family, child)]`, at most 6.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let local_re = rx(&[&cs(&format!(r"\b{LOCAL}\b"))], 0);
    if local_re.search(&clean[span.0..span.1], 0).is_some() {
        return vec![];
    }
    let result_re = rx(&[&cs(r"(?m)^(?P<indent>[ \t]*)(?P<var>[A-Za-z_]\w*)[ \t]*=[ \t]*[A-Za-z_]\w*\([^\n;]*\);[ \t]*\n")], MULTILINE);
    let call_re = rx(&[&cs(r"(?m)^(?P<indent>[ \t]*)(?P<callee>[A-Za-z_]\w*)\((?P<args>[^\n;]*)\);[ \t]*\n")], MULTILINE);
    let glob_re = rx(&[&cs(r"(?<![\w.>&*])([A-Za-z_]\w*)(?![\w(\[])")], 0);
    let keywords = ["if", "while", "for", "switch", "return"];
    let mut result: Vec<(Text, Text)> = vec![];
    for first in finditer(&result_re, &clean, opening + 1, span.1) {
        let Some(second) = call_re.match_at(&clean, first[1].unwrap()) else { continue };
        let g = |m: &[Option<usize>], n: usize| clean[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec();
        let callee = g(&second, 2);
        if keywords.iter().any(|k| callee == cs(k)) {
            continue;
        }
        let var = g(&first, 2);
        let args = g(&second, 3);
        let var_re = rx(&[&cs(r"\b"), &escape(&var), &cs(r"\b")], 0);
        if var_re.search(&args, 0).is_none() {
            continue;
        }
        let mut globs: Vec<Text> = vec![];
        for m in glob_re.find_all(&args) {
            let w = args[m[2].unwrap()..m[3].unwrap()].to_vec();
            if !globs.contains(&w) {
                globs.push(w);
            }
        }
        for glob in globs {
            let Some(kind) = scalar(source, header, &glob) else { continue };
            if glob == var {
                continue;
            }
            let sub_re = rx(&[&cs(r"(?<![\w.>&*])"), &escape(&glob), &cs(r"(?![\w(\[])")], 0);
            let new_args = sub(&sub_re, &args, &cs(&format!("*{LOCAL}")));
            let indent = g(&first, 1);
            let call = join(&[&indent, &callee, &cs("("), &new_args, &cs(");\n")]);
            let (fs, ss, se) = (first[0].unwrap(), second[0].unwrap(), second[1].unwrap());
            let text = join(&[
                &source[..fs],
                &indent,
                &cs("{\n"),
                &indent,
                &kind,
                &cs(&format!(" *{LOCAL} = &")),
                &glob,
                &cs(";\n"),
                &source[fs..ss],
                &call,
                &indent,
                &cs("}\n"),
                &source[se..],
            ]);
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_argument_address_stage.variants" => {
            let header = if a[2] == "none" { vec![] } else { text(a[2]) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
