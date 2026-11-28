//! param_address_local_repairs.py: a parameter reused as the address of a local array, given a local of its own.
use super::csource::{blank, find, rfind_str, sub};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, span};
use super::wave5_l_util::*;
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "param_address_local";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    let Some(rel) = region.iter().position(|c| *c == '{') else { return vec![] };
    let opening = sp.0 + rel;
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let signature = &clean[sp.0..opening];
    let tail = match signature.iter().rposition(|c| *c == '(') {
        Some(p) => &signature[p..],
        None if signature.is_empty() => signature,
        None => &signature[signature.len() - 1..],
    };
    let params: BTreeSet<Text> = re(r"(\w+)\s*(?=[,)])").find_all(tail).iter().map(|m| group(tail, m, 1).to_vec()).collect();
    let scope = &clean[opening..end];
    let arrays: BTreeSet<Text> = re_m(r"^[ \t]*[A-Za-z_][\w \t\*]*?\s(\w+)\s*\[[^\]]*\]\s*;")
        .find_all(scope).iter().map(|m| group(scope, m, 1).to_vec()).collect();
    let wrapper_tail = re(r"\s*\}\s*while\s*\(0\)\s*;");
    let wrapper_head = re(r"do\s*\{\s*$");
    let mut results = vec![];
    for assign in re(r"(?<![\w.>])(\w+) = (&?\w+);").find_all(scope) {
        let (param, value) = (group(scope, &assign, 1), group(scope, &assign, 2));
        let bare: Text = value.iter().skip_while(|c| **c == '&').cloned().collect();
        if !params.contains(param) || !arrays.contains(&bare) {
            continue;
        }
        let (lo, hi) = (opening + assign[0].unwrap(), opening + assign[1].unwrap());
        let later = &clean[hi..end];
        let p = esc(param);
        if re(&format!(r"(?<![\w.>]){p} (?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(later, 0).is_some()
            || re(&format!(r"\b{p}\b")).search(later, 0).is_none()
        {
            continue;
        }
        let local: Text = param.iter().cloned().chain(cs("_addr")).collect();
        if re(&format!(r"\b{}\b", esc(&local))).search(&clean, 0).is_some() {
            continue;
        }
        let swap = re(&format!(r"(?<![\w.>])\b{p}\b"));
        let body = sub(&swap, &source[hi..end], &local);
        let is_wrapper = wrapper_head.search(&clean[..lo], 0).is_some() && wrapper_tail.match_at(&clean[hi..], 0).is_some();
        let assignment = |t: &mut Text| {
            t.extend_from_slice(&local);
            t.extend(cs(" = "));
            t.extend_from_slice(value);
            t.push(';');
        };
        let mut keep: Text = source[..lo].to_vec();
        assignment(&mut keep);
        keep.extend_from_slice(&body);
        let mut decl: Text = cs("\n  void *");
        decl.extend_from_slice(&local);
        decl.push(';');
        let pieces: Vec<Text> = if is_wrapper {
            let start = rfind_str(&clean, &cs("do"), lo) as usize;
            let tail_end = hi + wrapper_tail.match_at(&clean[hi..], 0).unwrap()[1].unwrap();
            let body2 = sub(&swap, &source[tail_end..end], &local);
            let mut first: Text = source[..start].to_vec();
            assignment(&mut first);
            first.extend_from_slice(&body2);
            first.extend_from_slice(&source[end..]);
            let mut second = keep.clone();
            second.extend_from_slice(&source[end..]);
            vec![first, second]
        } else {
            let mut only = keep.clone();
            only.extend_from_slice(&source[end..]);
            vec![only]
        };
        for text in pieces {
            let mut t: Text = slice(&text, 0, opening + 1).to_vec();
            t.extend_from_slice(&decl);
            t.extend_from_slice(if opening + 1 <= text.len() { &text[opening + 1..] } else { &[] });
            results.push((FAMILY.to_string(), t));
        }
    }
    let _ = (finditer, span);
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_address_local_repairs.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]))))),
        _ => None,
    }
}
