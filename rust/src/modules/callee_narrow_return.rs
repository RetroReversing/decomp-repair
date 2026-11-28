//! callee_narrow_return.py: a callee declared to return a word whose results are only ever kept in one narrow local.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{group, re, re_m, rstrip, slice, span};
use super::wave5_l_util::*;

const NARROW: &str = r"(?:u16|s16|u8|s8)";

fn narrow_local(body: &[char], var: &[char]) -> Option<Text> {
    let m = re(&format!(r"(?<![\w.])({NARROW})[ \t]+{}[ \t]*(?:;|=|,)", esc(var))).search(body, 0)?;
    Some(group(body, &m, 1).to_vec())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let proto = re_m(&format!(
        r"^[ \t]*(?:extern[ \t]+)?(s32|u32|int|unsigned(?:[ \t]+int)?)[ \t]+({IDENT})[ \t]*\(([^;{{}}]*)\)[ \t]*;"
    ));
    let assign_re = re(&format!(r"(?:^|[;{{}}\s])({IDENT})\s*=\s*$"));
    let mut out = vec![];
    for p in proto.find_all(&clean[..part.opening]) {
        let f = group(clean, &p, 2);
        if f == name {
            continue;
        }
        let mut kinds: Vec<Text> = vec![];
        let mut ok = true;
        let call_re = re(&format!(r"(?<![\w.>]){}\s*(\()?", esc(f)));
        for call in call_re.find_all(body) {
            if call[2].is_none() {
                ok = false;
                break;
            }
            let before = rstrip(slice(body, 0, call[0].unwrap()));
            if matches!(before.last(), Some(';' | '{' | '}')) {
                continue;
            }
            let kind = assign_re.search(before, 0).and_then(|a| narrow_local(body, group(before, &a, 1)));
            let Some(kind) = kind else {
                ok = false;
                break;
            };
            if !kinds.contains(&kind) {
                kinds.push(kind);
            }
        }
        if ok && kinds.len() == 1 {
            let ts = span(&p, 1);
            out.push(("callee_narrow_return".to_string(), edit(source, &[(ts.0, ts.1, kinds.pop().unwrap())])));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_narrow_return.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
