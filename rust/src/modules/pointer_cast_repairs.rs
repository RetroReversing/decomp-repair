//! pointer_cast_repairs.py: a repeated pointer-to-integer cast through a small helper for old register allocators.
use super::{cs, rx};
use crate::modules::csource;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name, arch)`.
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<Text> {
    let a: String = arch.iter().collect();
    if !["mips", "ppc", "x86", "arm", "thumb"].contains(&a.as_str()) {
        return vec![];
    }
    let Some(span) = csource::find(source, name) else { return vec![] };
    let clean = csource::blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else {
        return vec![];
    };
    let body = &clean[opening..span.1.max(opening)];
    if body.contains(&'#') || rx(&[&cs(r"\bvolatile\b")], 0).search(&clean, 0).is_some() {
        return vec![];
    }
    let helper = cs("__repair_pointer_bits");
    if rx(&[&cs(r"\b"), &helper, &cs(r"\b")], 0).search(&clean, 0).is_some() {
        return vec![];
    }
    let pre = rx(&[&cs(&format!(r"\b(?:void|char|[su](?:8|16|32)|unsigned\s+(?:char|short|int))\s*\*\s*({IDENT})\s*[;,)]"))], 0);
    let pointers: Vec<Text> = pre.find_all(&clean).iter().map(|m| grp(&clean, m, 1).to_vec()).collect();
    let cast = rx(
        &[&cs(&format!(
            r"\(\s*(s32|u32|int|unsigned\s+int)\s*\)\s*({IDENT}(?:\s*->\s*{IDENT})*)(?!\w|\s*\()"
        ))],
        0,
    );
    let follow = rx(&[&cs(r"\s*(?:\[|\.|->|\+\+|--)")], 0);
    let ws = |t: &[char]| -> Text { t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect() };
    let mut groups: Vec<((Text, Text), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in cast.find_all(body) {
        let expr = ws(grp(body, &hit, 2));
        let tail = expr.windows(2).rposition(|w| w == ['-', '>']).map_or(&expr[..], |p| &expr[p + 2..]);
        if pointers.iter().filter(|p| p.as_slice() == tail).count() != 1 {
            continue;
        }
        if follow.match_at(&body[hit[1].unwrap()..], 0).is_some() {
            continue;
        }
        let key = (grp(body, &hit, 1).to_vec(), expr);
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(hit),
            None => groups.push((key, vec![hit])),
        }
    }
    let mut result = vec![];
    for ((typ, _), hits) in &groups {
        if hits.len() < 2 {
            continue;
        }
        let mut text = source.to_vec();
        for hit in hits.iter().rev() {
            let (a, b) = (opening + hit[0].unwrap(), opening + hit[1].unwrap());
            let operand = &source[opening + hit[4].unwrap()..opening + hit[5].unwrap()];
            text = join(&[&text[..a], &helper, &cs("("), operand, &cs(")"), &text[b..]]);
        }
        let ts: String = typ.iter().collect();
        let returned = if ts == "u32" || ts == "unsigned int" { "unsigned int" } else { "int" };
        let prefix = cs(&format!("static inline {returned} __repair_pointer_bits(void *value)\n{{\n  return ({returned})value;\n}}\n\n"));
        result.push(join(&[&prefix, &text]));
        if result.len() >= 2 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_cast_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |t| s(t))),
        _ => None,
    }
}
