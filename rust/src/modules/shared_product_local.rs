//! shared_product_local.py: a float field advanced by a product, the product staged in one shared local.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "shared_product_local";
const NAME: &str = "shared_product";

type S = Vec<char>;

fn has_name(t: &[char]) -> bool {
    rx(&[&cs(r"\b"), &cs(NAME), &cs(r"\b")], 0).search(t, 0).is_some()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi_c = hi.min(clean.len());
    let Some(opening) = (lo..hi_c).find(|&i| clean[i] == '{') else { return vec![] };
    if has_name(&clean[lo..hi_c]) {
        return vec![];
    }
    let update = rx(
        &[&cs(r"^(?P<indent>[ \t]*)(?P<lhs>[^\n;=!<>]*?[^\n;=!<>\s])[ \t]*=(?!=)[ \t]*(?P=lhs)[ \t]*\+[ \t]*(?P<term>[^\n;]*\*[^\n;]*);[ \t]*\n")],
        MULTILINE,
    );
    let float = rx(&[&cs(r"\b(f32|f64|float|double)\b")], 0);
    let view = &clean[..hi_c];
    // (start, end, indent, lhs, term, kind)
    let mut hits: Vec<(usize, usize, S, S, S, S)> = vec![];
    let (mut pos, mut adv) = (opening + 1, false);
    while let Some(c) = update.search_from(view, pos, adv) {
        let (st, en) = (c[0].unwrap(), c[1].unwrap());
        adv = en == st;
        pos = en;
        let g = |n: usize| view[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec();
        let (indent, lhs, term) = (g(1), g(2), g(3));
        if let Some(k) = float.search(&lhs, 0) {
            let kind = lhs[k[2].unwrap()..k[3].unwrap()].to_vec();
            hits.push((st, en, indent, lhs, term, kind));
        }
    }
    if hits.len() < 2 || hits.iter().any(|h| h.5 != hits[0].5) {
        return vec![];
    }
    let mut text = source.to_vec();
    for (st, en, indent, lhs, term, _) in hits.iter().rev() {
        let lhs = strip(lhs);
        let mut new = indent.clone();
        new.extend(cs(NAME));
        new.extend(cs(" = "));
        new.extend_from_slice(strip(term));
        new.extend(cs(";\n"));
        new.extend_from_slice(indent);
        new.extend_from_slice(lhs);
        new.extend(cs(" = "));
        new.extend_from_slice(lhs);
        new.extend(cs(" + "));
        new.extend(cs(NAME));
        new.extend(cs(";\n"));
        text.splice(*st..*en, new);
    }
    let brace = (opening..text.len()).find(|&i| text[i] == '{').unwrap();
    let nl = (brace..text.len()).find(|&i| text[i] == '\n').unwrap() + 1;
    let mut decl = cs("  ");
    decl.extend_from_slice(&hits[0].5);
    decl.push(' ');
    decl.extend(cs(NAME));
    decl.extend(cs(";\n"));
    text.splice(nl..nl, decl);
    if text == source {
        vec![]
    } else {
        vec![(cs(FAMILY), text)]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_product_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
