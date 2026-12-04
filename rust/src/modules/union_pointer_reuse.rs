//! union_pointer_reuse.py: split a phase union, then merge one pointer member into another pointer local
//! (`pointer_pair_repairs.reuse`), keeping merges that retire a member of the union. A flow nested beyond
//! `local_flow::MAX_DEPTH` is handed back (`ni`).
use super::integer_repair_support::IDENT;
use super::pattern_repairs::re;
use super::phase_storage_split_repairs;
use super::pointer_pair_repairs::reuse;
use super::wave21a_util::*;
use std::collections::BTreeSet;

const FAMILY: &str = "union_pointer_reuse";

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, Bail> {
    let Some(split) = phase_storage_split_repairs::split(source, name) else { return Ok(vec![]) };
    if split.is_empty() {
        return Ok(vec![]);
    }
    let ident = re(IDENT);
    let words = |t: &[char]| -> BTreeSet<Text> { ident.find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect() };
    let before = words(source);
    let made: Vec<Text> = words(&split).into_iter().filter(|w| !before.contains(w)).collect();
    let mut out = vec![];
    for (_, text) in reuse(&split, name, header)? {
        if made.iter().any(|m| !word_re(m).search(&text, 0).is_some()) {
            out.push((FAMILY, text));
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "union_pointer_reuse.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
