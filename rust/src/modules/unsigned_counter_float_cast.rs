//! unsigned_counter_float_cast.py: an unsigned counter converted to a float, written through `(s32)`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "unsigned_counter_float_cast";
/// `LIMIT`.
pub const LIMIT: usize = 6;

/// `variants(source, name, header='')` (the header is not read): `(family, new_source)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let end = part.end.min(part.clean.len());
    let decl = re(&format!(r"(?<![\w])(?:register\s+)?(?:u32|unsigned(?:\s+(?:int|long))?)\s+({IDENT})\s*[;,)=]"));
    let mut unsigned: Vec<Text> = vec![];
    for m in decl.find_all(&part.clean[..end]) {
        unsigned.push(group(&part.clean, &m, 1).to_vec());
    }
    let conversion = re(&format!(r"\(\s*(?:f32|f64|float|double)\s*\)\s*({IDENT})\b(?!\s*[(\[.]|\s*->)"));
    let mut sites: Vec<(Text, Vec<usize>)> = vec![];
    for hit in finditer(&conversion, &part.clean, part.opening, part.end) {
        let v = group(&part.clean, &hit, 1).to_vec();
        if unsigned.contains(&v) {
            let at = span(&hit, 1).0;
            match sites.iter_mut().find(|(n, _)| *n == v) {
                Some((_, l)) => l.push(at),
                None => sites.push((v, vec![at])),
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.truncate(LIMIT);
    let mut groups: Vec<Vec<&(Text, Vec<usize>)>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    groups.extend(sites.iter().map(|s| vec![s]));
    let mut out: Vec<(String, Text)> = vec![];
    for g in groups {
        let edits: Vec<_> = g.iter().flat_map(|(_, l)| l.iter().map(|&p| (p, p, cs("(s32) ")))).collect();
        let item = (FAMILY.to_string(), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_counter_float_cast.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
