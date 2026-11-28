//! void_pointer_drafts.py: m2c's literal byte offsets on void pointers spelled through `unsigned char *` casts.
//! `rewrite` returns `Err(())` where the Python raises (`clean.index('{')` finds no brace): the caller keeps the Python.
use super::jutil::*;
use super::{cs, csource, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashMap;

const NAME: &str = r"[A-Za-z_]\w*";

fn void_pointer() -> String {
    format!(r"(?P<type>(?:const\s+|volatile\s+)*void)\s*\*\s*(?P<name>{NAME})")
}
fn offset() -> &'static str {
    r"(?:0[xX][\da-fA-F]+|\d+)[uUlL]*"
}

/// `rewrite(source, name)`: `Ok(None)` is Python's `None`.
pub fn rewrite(source: &[char], name: &[char]) -> Result<Option<Vec<char>>, ()> {
    let Some((start, end)) = csource::find(source, name) else { return Ok(None) };
    let clean = csource::blank(source);
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return Err(()) };
    let body = &clean[opening + 1..end.max(opening + 1).min(clean.len())];
    // `clean[opening + 1:end]`: Python's slice is empty when end <= opening + 1.
    let param = rx(&[&cs(&format!(r"(?:\(|,)\s*{}\s*(?=[,)])", void_pointer()))], 0);
    let local = rx(&[&cs(&format!(r"^[ \t]*{}\s*;", void_pointer()))], MULTILINE);
    let assignment = rx(&[&cs(&format!(r"^[ \t]*(?:\*\s*)?{NAME}\s*=\s*(?P<base>{NAME})\s*[+-]\s*{}\s*;", offset()))], MULTILINE);
    let step = rx(&[&cs(&format!(r"^[ \t]*(?P<base>{NAME})\s*(?P<op>[+-])=\s*(?={}\s*;)", offset()))], MULTILINE);

    let mut pointers: HashMap<Vec<char>, Vec<char>> = HashMap::new();
    let head = &clean[start..opening];
    for m in param.find_all(head) {
        pointers.insert(named(&param, head, &m, "name").unwrap().to_vec(), named(&param, head, &m, "type").unwrap().to_vec());
    }
    for m in local.find_all(body) {
        if !body[..m[0].unwrap()].contains(&'{') {
            pointers.insert(named(&local, body, &m, "name").unwrap().to_vec(), named(&local, body, &m, "type").unwrap().to_vec());
        }
    }
    let byte_type = |ctype: &[char]| -> Vec<char> {
        let base = ctype.strip_suffix(&cs("void")[..]).unwrap_or(ctype);
        join(&[base, &cs("unsigned char")])
    };
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in assignment.find_all(body) {
        let base = named(&assignment, body, &m, "base").unwrap();
        if let Some(ct) = pointers.get(base) {
            let at = named_span(&assignment, &m, "base").unwrap().0;
            edits.push((at, at, join(&[&cs("("), &byte_type(ct), &cs(" *) ")])));
        }
    }
    for m in step.find_all(body) {
        let base = named(&step, body, &m, "base").unwrap();
        if let Some(ct) = pointers.get(base) {
            let op = named(&step, body, &m, "op").unwrap();
            let (bs, _) = named_span(&step, &m, "base").unwrap();
            let text = join(&[base, &cs(" = ("), &byte_type(ct), &cs(" *) "), base, &cs(" "), op, &cs(" ")]);
            edits.push((bs, m[1].unwrap(), text));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    edits.sort();
    edits.reverse();
    let mut src = source.to_vec();
    for (s, e, r) in edits {
        src = join(&[sl(&src, 0, opening + 1 + s), &r, sl(&src, opening + 1 + e, usize::MAX)]);
    }
    Ok(Some(src))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_pointer_drafts.rewrite" => Some(match rewrite(&text(a[0]), &text(a[1])) {
            Err(()) => "ni".into(),
            Ok(v) => opt(v, |v| s(&v)),
        }),
        _ => None,
    }
}
