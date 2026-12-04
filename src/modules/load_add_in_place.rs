//! load_add_in_place.py: a pointer loaded from a field and offset in one expression, written as a load into the local
//! and an add to it (GCC 2.7.2, KMC, N64).
use super::fmt::*;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "load_add_in_place";
const EVERY: &str = "load_add_in_place_all";
const MAX_CHILDREN: usize = 8;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let start_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*\("));
    let cast_re = re(r"\s*\(([\w\s]+?[\s*]*\*)\s*\)\s*\(");
    let tail_re = re(r"\s*\+\s*([^;{}]+);");
    let (mut out, mut edits): (Vec<(String, Text)>, Vec<Edit>) = (vec![], vec![]);
    for hit in finditer(&start_re, clean, part.opening + 1, part.end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if !matches!(rstrip(slice(clean, part.opening + 1, hs)).last(), Some(';' | '{' | '}')) {
            continue;
        }
        let Some(outer) = close_paren(clean, he - 1) else { continue };
        let inner = slice(clean, he, outer - 1);
        let Some(cast) = cast_re.match_at(inner, 0) else { continue };
        let load_open = he + cast[1].unwrap() - 1;
        let Some(load_end) = close_paren(clean, load_open) else { continue };
        if load_end != outer - 1 {
            continue;
        }
        let load = strip(slice(clean, load_open + 1, load_end - 1));
        if load.first() != Some(&'*') {
            continue;
        }
        let after = slice_from(clean, outer);
        let Some(tail) = tail_re.match_at(after, 0) else { continue };
        let v = group(clean, &hit, 1);
        let ev: String = escape(v).iter().collect();
        let word = re(&format!(r"(?<![\w.>]){ev}\b"));
        let rest_span = span(&tail, 1);
        if word.search(group(after, &tail, 1), 0).is_some() || word.search(load, 0).is_some() {
            continue;
        }
        let end = outer + tail[1].unwrap();
        let rest = strip(slice(source, outer + rest_span.0, outer + rest_span.1));
        let cast_t = group(inner, &cast, 1);
        let mut text = v.to_vec();
        text.extend(cs(" = "));
        text.extend_from_slice(strip(slice(source, he + cast[1].unwrap(), load_end - 1)));
        text.extend(cs("; "));
        text.extend_from_slice(v);
        text.extend(cs(" = ("));
        text.extend_from_slice(strip(cast_t));
        text.extend(cs(") "));
        text.extend_from_slice(v);
        text.extend(cs(" + "));
        text.extend_from_slice(rest);
        text.push(';');
        edits.push((hs, end, text));
        out.push((FAMILY.to_string(), edit(source, &[edits[edits.len() - 1].clone()])));
        if edits.len() >= MAX_CHILDREN {
            break;
        }
    }
    if edits.len() > 1 {
        out.push((EVERY.to_string(), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    match name {
        "load_add_in_place.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
