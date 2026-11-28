//! pointer_index_carrier.py: a record pointer that first holds the widened index it is computed from
//! (`p = (i * 0x24) + TABLE;` -> `p = (T *)(s32)i; p = ((s32)p * 0x24) + TABLE;`). At most 4 proposals.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

const FAMILY: &str = "pointer_index_carrier";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const LIMIT: usize = 4;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_body(source, name)`: the offsets of the function's braces.
fn body(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean[span.0..span.1.min(clean.len())].iter().position(|&c| c == '{')? + span.0;
    let mut depth = 0i32;
    for i in opening..span.1 {
        depth += (clean[i] == '{') as i32 - (clean[i] == '}') as i32;
        if depth == 0 {
            return Some((opening, i + 1));
        }
    }
    None
}

struct Form {
    re: Regex,
    i: usize,
    k: usize,
    b: usize,
    first: bool,
}

/// `variants(source, name)`: `[(family, child)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((opening, end)) = body(source, name) else { return vec![] };
    let body = &source[opening..end];
    let ptr_re = rx(&[&cs(&format!(r"(?m)^[ \t]*(?P<t>(?:const\s+)?{ID}(?:\s+{ID})?)\s*\*\s*(?P<p>{ID})\s*;"))], MULTILINE);
    let mut pointers: Vec<(Text, Text)> = vec![];
    for m in ptr_re.find_all(body) {
        let t = strip(&body[m[2].unwrap()..m[3].unwrap()]).to_vec();
        let p = body[m[4].unwrap()..m[5].unwrap()].to_vec();
        match pointers.iter_mut().find(|(k, _)| *k == p) {
            Some(e) => e.1 = t,
            None => pointers.push((p, t)),
        }
    }
    if pointers.is_empty() {
        return vec![];
    }
    let forms = [
        Form { re: rx(&[&cs(&format!(r"(?:\(?\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\)?\s*\+\s*(?P<b>{ID}))\Z"))], 0), i: 1, k: 2, b: 3, first: true },
        Form { re: rx(&[&cs(&format!(r"(?:(?P<b>{ID})\s*\+\s*\(?\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\)?)\Z"))], 0), b: 1, i: 2, k: 3, first: false },
        Form { re: rx(&[&cs(&format!(r"(?:&\s*(?P<b>{ID})\s*\[\s*(?P<i>{ID})\s*\*\s*(?P<k>{NUM})\s*\])\Z"))], 0), b: 1, i: 2, k: 3, first: false },
    ];
    let stmt = rx(&[&cs(&format!(r"(?m)^(?P<ind>[ \t]*)(?P<p>{ID})\s*=\s*(?P<rhs>[^;\n]+);[ \t]*$"))], MULTILINE);
    let mut out = vec![];
    for m in stmt.find_all(body) {
        let g = |n: usize| &body[m[2 * n].unwrap()..m[2 * n + 1].unwrap()];
        let p = g(2);
        let Some((_, t)) = pointers.iter().find(|(k, _)| k == p) else { continue };
        let rhs = strip(g(3));
        for form in &forms {
            let Some(f) = form.re.match_at(rhs, 0) else { continue };
            let h = |n: usize| &rhs[f[2 * n].unwrap()..f[2 * n + 1].unwrap()];
            if h(form.i) == p || h(form.b) == p {
                continue;
            }
            let template = |p: &[char]| {
                if form.first {
                    join(&[&cs("(((s32)"), p, &cs(" * "), h(form.k), &cs(") + "), h(form.b), &cs(")")])
                } else {
                    join(&[&cs("("), h(form.b), &cs(" + ((s32)"), p, &cs(" * "), h(form.k), &cs("))")])
                }
            };
            let mut address = template(p);
            if *t != cs("void") {
                address = join(&[&cs("("), t, &cs(" *)"), &address]);
            }
            let ind = g(1);
            let new = join(&[ind, p, &cs(" = ("), t, &cs(" *)(s32)"), h(form.i), &cs(";\n"), ind, p, &cs(" = "), &address, &cs(";")]);
            let start = opening + m[0].unwrap();
            out.push((cs(FAMILY), join(&[&source[..start], &new, &source[opening + m[1].unwrap()..]])));
            break;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_index_carrier.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
