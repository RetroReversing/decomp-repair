//! shared_constant_store_repairs.py: a constant stored once through a label m2c merged (`v = 1; block_30: store(v);
//! ... return;` reached by `v = 2; goto block_30;`) written as the store at each site, returning or breaking after
//! the jump's store. The Python edits a text whose offsets were computed on the original (a jump above the label
//! shifts them); this port applies the edits in the same order on the same offsets, so the answers agree.
use super::csource::{blank, find, sub};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, slice_from, span};
use super::cs;

const FAMILY: &str = "shared_constant_store";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(region) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let limit = region.1.min(clean.len());
    let Some(opening) = (region.0..limit).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let mut result: Vec<(Text, Text)> = vec![];
    let shape = re_m(&format!(
        r"^(?P<indent>[ \t]*)(?P<v>{IDENT})\s*=\s*(?P<k>{NUMBER})\s*;[ \t]*\n(?P<label>{IDENT}):[ \t]*\n(?P<sindent>[ \t]*)(?P<stmt>[^\n;{{}}]*;)[ \t]*\n(?P<after>(?:[ \t]*\}}[ \t]*\n)*[ \t]*return\s*;)"
    ));
    let n = |k: &str| shape.names[k];
    let function = slice(&clean, opening, end);
    for hit in finditer(&shape, &clean, opening, end) {
        let (var, label) = (s(group(&clean, &hit, n("v"))), s(group(&clean, &hit, n("label"))));
        let (ss, se) = span(&hit, n("stmt"));
        let stmt: Text = slice(source, ss, se).to_vec();
        let word = re(&format!(r"(?<![\w.>]){var}\b"));
        let assigned = re(&format!(r"(?<![\w.>]){var}\s*=(?!=)"));
        if word.find_all(&stmt).len() != 1 || assigned.search(&stmt, 0).is_some() {
            continue;
        }
        let jump_rx = re_m(&format!(
            r"^(?P<indent>[ \t]*){var}\s*=\s*(?P<k>{NUMBER})\s*;\s*\n[ \t]*goto\s+{label}\s*;[ \t]*\n"
        ));
        let jumps = finditer(&jump_rx, function, 0, function.len());
        let mentions = word.find_all(function).len();
        if jumps.is_empty() || mentions != 3 + jumps.len() {
            continue;
        }
        if re(&format!(r"\bgoto\s+{label}\b")).find_all(function).len() != jumps.len() {
            continue;
        }
        let (jindent, jk) = (jump_rx.names["indent"], jump_rx.names["k"]);
        for ending in ["return;", "break;"] {
            let mut text = source.to_vec();
            for jump in jumps.iter().rev() {
                let (a, b) = (opening + jump[0].unwrap(), opening + jump[1].unwrap());
                let (ks, ke) = span(jump, jk);
                let k = slice(source, opening + ks, opening + ke);
                let own = sub(&word, &stmt, k);
                let indent = group(function, jump, jindent);
                let mut t = slice(&text, 0, a).to_vec();
                t.extend_from_slice(indent);
                t.extend_from_slice(&own);
                t.push('\n');
                t.extend_from_slice(indent);
                t.extend(cs(ending));
                t.push('\n');
                t.extend_from_slice(slice_from(&text, b));
                text = t;
            }
            let (ks, ke) = span(&hit, n("k"));
            let site = sub(&word, &stmt, slice(source, ks, ke));
            let mut t = slice(&text, 0, hit[0].unwrap()).to_vec();
            t.extend_from_slice(group(&clean, &hit, n("sindent")));
            t.extend_from_slice(&site);
            t.push('\n');
            t.extend_from_slice(slice_from(&text, span(&hit, n("after")).0));
            text = t;
            let declared = re_m(&format!(r"^[ \t]*[\w ]+?[\s*]+{var}\s*;[ \t]*\n")).search(slice_from(&text, opening), 0);
            if let Some(d) = declared {
                let mut t = slice(&text, 0, opening + d[0].unwrap()).to_vec();
                t.extend_from_slice(slice_from(&text, opening + d[1].unwrap()));
                text = t;
            }
            if text != source && !result.iter().any(|(_, t)| t == &text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(2);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_constant_store_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)]))),
        _ => None,
    }
}
