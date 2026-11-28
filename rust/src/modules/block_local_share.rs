//! block_local_share.py: block-scoped temporaries of several switch arms written as one function-level local.
//! Complete for every argument (no `None`/keep-Python domain). `variants(source, name)`.
use super::c_scan;
use super::integer_repair_support::{address_taken, edit, view, IDENT, INTEGER};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "block_local_share";
const LIMIT: usize = 12;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

struct Block {
    hit: Vec<Option<usize>>,
    end: usize,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let decl = re(&format!(
        r"\{{(\s*)((?:(?:const|volatile|struct|union|unsigned|signed)\s+)*{IDENT})\s*(\*[\s*]*)?({IDENT})\s*=\s*([^;{{}}]+);"
    ));
    let clean = &part.clean;
    let integer = format!(r"{INTEGER}");
    // (type, stars, name) -> blocks, in first-seen order
    let mut groups: Vec<((Text, Text, Text), Vec<Block>)> = vec![];
    for hit in finditer(&decl, clean, part.opening + 1, part.end - 1) {
        let kind = grp(clean, &hit, 2).unwrap().to_vec();
        let stars_raw = grp(clean, &hit, 3);
        if stars_raw.is_none() && fullmatch(&[&cs(&integer)], 0, &kind).is_none() {
            continue;
        }
        let Some(end) = c_scan::close(clean, hit[0].unwrap() as isize, &['{'], &['}']) else { continue };
        if end <= 0 {
            continue;
        }
        let stars: Text = stars_raw.unwrap_or(&[]).iter().copied().filter(|&c| !py_isspace(c)).collect();
        let var = grp(clean, &hit, 4).unwrap().to_vec();
        let key = (kind, stars, var);
        let block = Block { hit, end: end as usize };
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(block),
            None => groups.push((key, vec![block])),
        }
    }
    let mut results: Vec<(Text, Text)> = vec![];
    let top = part.opening + 1;
    let indent_text = {
        let tail = slice(clean, top, part.end);
        let m = re(r"\n?([ \t]*)").match_at(tail, 0).unwrap();
        let g = grp(tail, &m, 1).unwrap().to_vec();
        if g.is_empty() { cs("    ") } else { g }
    };
    for ((kind, stars, var), blocks) in &groups {
        if blocks.len() < 2 || address_taken(part.body(), var) {
            continue;
        }
        let inside: Vec<(usize, usize)> = blocks.iter().map(|b| (b.hit[0].unwrap(), b.end)).collect();
        let word = re(&format!(r"\b{}\b", st(var)));
        let upto = slice(clean, 0, part.end);
        let outside = word.find_all(upto).iter().any(|u| {
            let s = u[0].unwrap();
            s > part.opening && !inside.iter().any(|&(lo, hi)| lo < s && s < hi)
        });
        if outside || word.search(slice(clean, 0, part.opening), 0).is_some() {
            continue;
        }
        let mut choices: Vec<Vec<&Block>> = vec![];
        if blocks.len() > 2 {
            choices.push(blocks.iter().collect());
        }
        for i in 0..blocks.len() - 1 {
            choices.push(blocks[i..i + 2].iter().collect());
        }
        for chosen in choices {
            let mut ins: Text = cs("\n");
            ins.extend_from_slice(&indent_text);
            ins.extend_from_slice(kind);
            ins.push(' ');
            ins.extend_from_slice(stars);
            ins.extend_from_slice(var);
            ins.push(';');
            let mut edits: Vec<Edit> = vec![(top, top, ins)];
            for b in &chosen {
                edits.push((span(&b.hit, 2).0, span(&b.hit, 4).0, vec![]));
            }
            let text = edit(source, &edits);
            let item = (cs(FAMILY), text.clone());
            if text != source && !results.contains(&item) {
                results.push(item);
            }
            if results.len() >= LIMIT {
                return results;
            }
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "block_local_share.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
