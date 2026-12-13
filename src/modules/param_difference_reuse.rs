//! param_difference_reuse.py: a float difference, and its reciprocal, written back into the parameter they were computed from.
//! Complete; a `shared_return_hoist` or `tile_arm_chains.shared_return_split` hand-back is handed back ("ni").
use super::cs;
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::tile_arm_chains::shared_return_split;
use super::wave24a_util::{esc, st};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "param_difference_reuse";
const LIMIT: usize = 8;
const FLOAT: &str = r"(?:f32|float)";

fn parameters(part: &View, name: &[char]) -> BTreeSet<Text> {
    let head_text = &part.clean[..(part.opening + 1).min(part.clean.len())];
    let heads = finditer(&re(&format!(r"\b{}\s*\(([^(){{}};]*)\)\s*\{{", esc(name))), head_text, 0, head_text.len());
    let Some(last) = heads.last() else { return BTreeSet::new() };
    let h = group(head_text, last, 1);
    finditer(&re(&format!(r"(?:^|,)\s*{FLOAT}\s+({IDENT})\s*(?=,|$)")), h, 0, h.len()).iter().map(|m| group(h, m, 1).to_vec()).collect()
}

/// `_step`: rename the first qualifying local; `None` when none qualifies. `diff`: the differences pass (else reciprocals).
fn step(source: &[char], name: &[char], diff: bool, parameters_of_source: &BTreeSet<Text>) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let body = slice(clean, part.opening, part.end);
    let amp: Text = {
        let mut out = vec![];
        let mut i = 0;
        while i < body.len() {
            if body[i] == '&' && body.get(i + 1) == Some(&'&') {
                out.extend([' ', ' ']);
                i += 2;
            } else {
                out.push(body[i]);
                i += 1;
            }
        }
        out
    };
    if re(r"\b(?:for|while|do)\b|(?&)\s*[A-Za-z_]").search(&amp, 0).is_some() {
        return None;
    }
    let pattern = if diff {
        re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*-\s*{IDENT}\s*;"))
    } else {
        re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*1(?:\.0*)?f?\s*/\s*({IDENT})\s*;"))
    };
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let (local, target) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let declaration = re_m(&format!(r"^[ \t]*{FLOAT}\s+{}\s*;\n?", esc(&local))).search(body, 0);
        let Some(declaration) = declaration else { continue };
        if local == target {
            continue;
        }
        let ok = if diff {
            parameters_of_source.contains(&target)
        } else {
            parameters(&part, name).contains(&target)
                || re_m(&format!(r"^[ \t]*{FLOAT}\s+{}\s*;", esc(&target))).search(body, 0).is_some()
        };
        if !ok {
            continue;
        }
        let l = esc(&local);
        if finditer(&re(&format!(r"\b{l}\b\s*(?:[-+*/]?=(?!=)|\+\+|--)")), body, 0, body.len()).len() != 1 {
            continue;
        }
        if re(&format!(r"\b{}\b", esc(&target))).search(slice(clean, hit[1].unwrap(), part.end), 0).is_some() {
            continue;
        }
        let start = part.opening + declaration[0].unwrap();
        let stop = part.opening + declaration[1].unwrap();
        let mut text = source[..start].to_vec();
        text.extend_from_slice(&source[stop..]);
        let (head, tail) = text.split_at(part.opening.min(text.len()));
        let replaced = super::csource::sub(&re(&format!(r"(?<![.>\w]){l}\b")), tail, &target);
        let mut out = head.to_vec();
        out.extend(replaced);
        return Some(out);
    }
    None
}

fn repeat(source: &[char], name: &[char], diff: bool, params: &BTreeSet<Text>) -> Text {
    let mut source = source.to_vec();
    for _ in 0..12 {
        match step(&source, name, diff, params) {
            Some(changed) => source = changed,
            None => break,
        }
    }
    source
}

fn reused(source: &[char], name: &[char]) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let params = parameters(&part, name);
    let differences = repeat(source, name, true, &params);
    let both = repeat(&differences, name, false, &params);
    [both, differences].into_iter().filter(|t| t != source).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(Text, Text)>, ()> {
    let mut bases: Vec<Text> = super::shared_return_hoist::variants(source, name).ok_or(())?.into_iter().map(|(_, t)| t).collect();
    bases.push(source.to_vec());
    let mut out: Vec<Text> = vec![];
    for base in bases {
        for text in reused(&base, name) {
            let mut children: Vec<Text> = shared_return_split(&text, name).map_err(|_| ())?.into_iter().map(|(_, t)| t).collect();
            children.push(text);
            for child in children {
                if !out.contains(&child) {
                    out.push(child);
                }
            }
        }
    }
    out.truncate(LIMIT);
    let _ = st;
    Ok(out.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_difference_reuse.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Ok(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
