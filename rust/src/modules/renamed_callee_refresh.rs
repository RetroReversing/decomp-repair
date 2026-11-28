//! renamed_callee_refresh.py: a call to a function the project has since renamed, rewritten to the name the target calls.
use super::csource::sub;
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{group, re, re_m, slice};
use super::wave5_l_util::*;
use super::cs;
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "renamed_callee_refresh";
const NOT_CALLS: [&str; 12] = ["if", "while", "for", "switch", "return", "sizeof", "else", "do", "case", "defined", "typeof", "__attribute__"];

fn called(body: &[char]) -> BTreeMap<Text, usize> {
    let mut counts = BTreeMap::new();
    for hit in re(&format!(r"(?<![\w.>])({IDENT})[ \t]*\(")).find_all(body) {
        let n = group(body, &hit, 1).to_vec();
        if !NOT_CALLS.iter().any(|c| c.chars().eq(n.iter().cloned())) {
            *counts.entry(n).or_insert(0) += 1;
        }
    }
    counts
}

pub fn defined(source: &[char]) -> BTreeSet<Text> {
    re_m(&format!(r"^[^\n;]*?\b({IDENT})[ \t]*\([^;{{}}]*\)[ \t\n]*\{{"))
        .find_all(source).iter().map(|m| group(source, m, 1).to_vec()).collect()
}

pub fn pairs(source: &[char], body: &[char], asm: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut targets: BTreeMap<Text, usize> = BTreeMap::new();
    for hit in re(r"\bjal[ \t]+([A-Za-z_?][\w$.?]*)").find_all(asm) {
        let g = group(asm, &hit, 1);
        let k: Text = g.iter().skip_while(|c| **c == '?').cloned().collect();
        *targets.entry(k).or_insert(0) += 1;
    }
    let calls = called(body);
    let mut def = defined(source);
    def.insert(name.to_vec());
    let words: BTreeSet<Text> = re(r"[A-Za-z_]\w*").find_all(asm).iter().map(|m| group(asm, m, 0).to_vec()).collect();
    let stale: Vec<(&Text, usize)> = calls.iter().filter(|(n, _)| !def.contains(*n) && !targets.contains_key(*n) && !words.contains(*n)).map(|(n, k)| (n, *k)).collect();
    let unclaimed: Vec<(&Text, usize)> = targets.iter().filter(|(n, _)| !calls.contains_key(*n) && !def.contains(*n)).map(|(n, k)| (n, *k)).collect();
    let counts: BTreeSet<usize> = stale.iter().map(|(_, k)| *k).collect();
    let mut out = vec![];
    for count in counts {
        let old: Vec<&Text> = stale.iter().filter(|(_, k)| *k == count).map(|(n, _)| *n).collect();
        let new: Vec<&Text> = unclaimed.iter().filter(|(_, k)| *k == count).map(|(n, _)| *n).collect();
        if old.len() == 1 && new.len() == 1 && re(&format!(r"\b{}\b", esc(new[0]))).search(source, 0).is_none() {
            out.push((old[0].clone(), new[0].clone()));
        }
    }
    out
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let ps = pairs(source, slice(&part.clean, part.opening, part.end), asm, name);
    if ps.is_empty() {
        return vec![];
    }
    let mut text = source.to_vec();
    for (old, new) in &ps {
        text = sub(&re(&format!(r"\b{}\b", esc(old))), &text, new);
    }
    let _ = cs;
    if text != source { vec![(FAMILY.to_string(), text)] } else { vec![] }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "renamed_callee_refresh.variants" => {
            let asm = a.get(2).map_or(vec![], |h| text(h));
            Some(answer(Some(variants(&text(a[0]), &text(a[1]), &asm))))
        }
        _ => None,
    }
}
