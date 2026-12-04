//! guard_value_literal.py: a name read back inside the arm that tested it equal to a number, written as the number.
//! Complete for every argument (an unparsed function is the empty answer, as in the Python).
use super::csource::{blank, find};
use super::goto_structure_repairs::Arena;
use super::pattern_repairs::{close, group, re, slice};
use super::wave24a_util::{fullmatch, st};
use super::cs;
use std::collections::BTreeMap;

type Text = Vec<char>;

const FAMILY: &str = "guard_value_literal";
const MAX_SITES: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";

/// `_sites(clean, opening, end)`: `((start, end), value)` of each read to replace, sorted, at most `MAX_SITES`.
fn sites(clean: &[char], opening: usize, end: usize) -> Vec<((usize, usize), Text)> {
    let mut a = Arena::empty();
    let Ok(root) = a.parse(clean, opening + 1, end - 1) else { return vec![] };
    let test_re = format!(r"\s*(?P<name>{ID})\s*(?P<op>==|!=)\s*(?P<value>-?(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?)\s*");
    let mut found: BTreeMap<(usize, usize), Text> = BTreeMap::new();
    for (s, _) in a.walked(&a.lists[root].clone()) {
        let stmt = &a.sts[s];
        if stmt.kind != "if" {
            continue;
        }
        let Some(cond) = stmt.cond else { continue };
        let Some(test) = fullmatch(&test_re, slice(clean, cond.0, cond.1)) else { continue };
        let cond_text = slice(clean, cond.0, cond.1);
        let (name, op, value) = (group(cond_text, &test, 1), group(cond_text, &test, 2), group(cond_text, &test, 3));
        let part = if op == ['=', '='] { stmt.then.as_ref() } else { stmt.other.as_ref() };
        let Some(part) = part else { continue };
        let list = &a.lists[part.list];
        if list.is_empty() {
            continue;
        }
        let (lo, hi) = (a.sts[list[0]].start, a.sts[*list.last().unwrap()].end);
        let arm = slice(clean, lo, hi);
        let n = st(name);
        let write = re(&format!(
            r"(?<![\w.>]){n}\s*(?:\+\+|--|(?:<<|>>|[+*/%&|^\-])?=(?!=))|(?:\+\+|--)\s*{n}\b|(?<!&)&\s*{n}\b"
        ));
        if write.search(arm, 0).is_some() {
            continue;
        }
        let copy = re(&format!(r"(?<![=!<>+\-*/%&|^])=\s*(?P<read>(?:\(\s*{ID}\s*\**\s*\)\s*)?{n})\s*;"));
        for hit in super::pattern_repairs::finditer(&copy, arm, 0, arm.len()) {
            found.entry((lo + hit[2].unwrap(), lo + hit[3].unwrap())).or_insert_with(|| value.to_vec());
        }
    }
    found.into_iter().take(MAX_SITES).collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let sites = sites(&clean, opening, end);
    if sites.is_empty() {
        return vec![];
    }
    let written = |chosen: &[((usize, usize), Text)]| -> Text {
        let mut out = source.to_vec();
        for ((a, b), value) in chosen.iter().rev() {
            let mut next = out[..*a].to_vec();
            next.extend_from_slice(value);
            next.extend_from_slice(&out[*b..]);
            out = next;
        }
        out
    };
    let mut groups: Vec<Vec<((usize, usize), Text)>> = vec![sites.clone()];
    if sites.len() > 1 {
        groups.extend(sites.iter().map(|s| vec![s.clone()]));
    }
    groups.iter().map(|g| (cs(FAMILY), written(g))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_value_literal.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
