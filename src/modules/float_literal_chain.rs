//! float_literal_chain.py: a literal held in a local and stored through several statements, written as one chained assignment.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use crate::pyre::{DOTALL, MULTILINE};
use std::collections::HashSet;

const ID: &str = r"[A-Za-z_]\w*";
const LITERAL: &str = r"[-+]?(?:\d+\.\d*(?:[eE][-+]?\d+)?[fF]?|\d+[fF]|0[xX][0-9A-Fa-f]+|\d+)";
const TYPES: &str = r"(?:f32|float|f64|double|s32|u32|int|unsigned int|s16|u16|s8|u8)";

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let sp = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let opening = find_ch(&clean, '{', sp.0, sp.1);
    let closing = rfind_ch(&clean, '}', 0, sp.1);
    if opening < 0 || closing < opening || re(r"^\s*#", MULTILINE).search(sl(&clean, sp.0, sp.1), 0).is_some() { return vec![]; }
    let (opening, closing) = (opening as usize, closing as usize);
    let assign = re(&format!(r"(?<![\w.>])({ID}) = ({LITERAL});"), 0);
    let fence_close = re(r"\s*\}\s*while \(0\);", 0);
    let store_re = re(&format!(r"\s*([^;{{}}=\n!<>][^;{{}}\n]*?[^;{{}}=\s!<>])\s*=\s*({ID})\s*;"), 0);
    let bad_lv = re(r"\bif\b|\breturn\b|\bwhile\b", 0);
    let opener_re = re(r"(?s)\bdo\s*\{\s*((?:[^;{}]*;)\s*)\Z", 0);
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&assign, &clean, opening, closing) {
        let local = g(&clean, &m, 1).to_vec();
        let literal = g(&clean, &m, 2).to_vec();
        let loc: String = local.iter().collect();
        let (m0, m1) = (m[0].unwrap(), m[1].unwrap());
        if re(&format!(r"(?m)^\s*{TYPES}\s+{loc}\s*;"), 0).search(sl(&clean, opening, closing), 0).is_none() { continue; }
        let mut at = m1;
        let fence = fence_close.match_at(&clean, at);
        if let Some(f) = &fence { at = f[1].unwrap(); }
        let mut stores: Vec<(usize, usize, Text)> = vec![];
        loop {
            let store = match store_re.match_at(&clean, at) { Some(s) => s, None => break };
            if g(&clean, &store, 2) != local.as_slice() || bad_lv.search(g(&clean, &store, 1), 0).is_some() { break; }
            let (s0, s1) = (store[0].unwrap(), store[1].unwrap());
            stores.push((s0, s1, strip(g(&clean, &store, 1)).to_vec()));
            at = s1;
        }
        if stores.len() < 2 { continue; }
        let end = stores.last().unwrap().1;
        let word = re(&format!(r"\b{loc}\b"), 0);
        if word.search(sl(&clean, end, closing), 0).is_some() { continue; }
        if word.search(sl(&clean, m1, stores[0].0), 0).is_some() { continue; }
        let mut lvs: Vec<Text> = stores.iter().rev().map(|x| x.2.clone()).collect();
        lvs.push(literal.clone());
        let mut chain: Text = lvs.join(&cs(" = ")[..]);
        chain.push(';');
        let mut first = m0;
        while first > 0 && (source[first - 1] == ' ' || source[first - 1] == '\t') { first -= 1; }
        let gap = sl(source, m1, stores[0].0);
        let lead_full = sl(source, stores[0].0, stores[0].1);
        let lead = &lead_full[..lead_full.len() - lstrip(lead_full).len()];
        out.push((cs("float_literal_chain"), cat(&[sl(source, 0, first), gap, lead, &chain, from(source, end)])));
        if fence.is_some() {
            let head = &clean[..m0];
            if let Some(opener) = opener_re.search(head, 0) {
                let o1 = opener[2].unwrap();
                if sl(&clean, o1, m0).iter().filter(|&&c| c == ';').count() == 1 {
                    let inner = strip(sl(source, o1, m0));
                    let mut begin = opener[0].unwrap();
                    while begin > 0 && (source[begin - 1] == ' ' || source[begin - 1] == '\t') { begin -= 1; }
                    out.push((cs("float_literal_chain"), cat(&[sl(source, 0, begin), inner, lead, &chain, from(source, end)])));
                }
            }
        }
    }
    let _ = DOTALL;
    let mut seen: HashSet<Text> = HashSet::new();
    let mut unique = vec![];
    for item in out {
        if item.1 != source && seen.insert(item.1.clone()) { unique.push(item); }
    }
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
