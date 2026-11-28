//! unsigned_float_arg_unify.py: an unsigned local converted to float through a signed double cast, written as the plain
//! conversion at every use (and the identical-arm guards dropped).
use super::escape;
use super::identical_arm_collapse_repairs as collapse;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::wave6m_util::*;

const FAMILY: &str = "unsigned_float_arg_unify";

fn collapse_all(mut source: Text, name: &[char]) -> Text {
    for _ in 0..8 {
        let children = collapse::variants(&source, name, true);
        match children.into_iter().next() {
            None => return source,
            Some((_, t)) => source = t,
        }
    }
    source
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let unsigned = re(&format!(r"\b(?:u32|unsigned\s+int|unsigned\s+long|unsigned)\s+({IDENT})\s*;"));
    let mut out: Vec<Text> = vec![];
    for decl in finditer(&unsigned, clean, part.opening + 1, part.end) {
        let local = group(clean, &decl, 1).to_vec();
        let ls = escape(&local).iter().collect::<String>();
        let (d0, d1) = span(&decl, 0);
        let shadow = re(&format!(r"\b{ls}\s*[;=,\[]"));
        if !shadow.find_all(&clean[part.opening + 1..d0.max(part.opening + 1)]).is_empty() {
            continue;
        }
        let casts = re(&format!(
            r"\(\s*(?:f32|float)\s*\)\s*\(\s*(?:f64|double)\s*\)\s*(\(\s*(?:s32|int|signed\s+int)\s*\)\s*)?{ls}\b(?!\s*(?:\[|\(|->|\.))"
        ));
        let hits = finditer(&casts, clean, d1, part.end);
        if hits.is_empty() || !hits.iter().any(|h| h[2].is_some()) {
            continue;
        }
        let rep = cat(&[&chars("(f32)"), &local]);
        let edits: Vec<_> = hits.iter().map(|h| (h[0].unwrap(), h[1].unwrap(), rep.clone())).collect();
        let casted = edit(source, &edits);
        let both = collapse_all(casted.clone(), name);
        for child in [both, casted] {
            if child != source && !out.contains(&child) {
                out.push(child);
            }
        }
    }
    out.truncate(4);
    out.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "unsigned_float_arg_unify.variants" => Some(encode_variants(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
