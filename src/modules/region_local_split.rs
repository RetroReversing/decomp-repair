//! region_local_split.py: one scratch local reused by two unrelated `goto` ladders, given a name per ladder.
//! `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::wave3_m_util::grp;
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "region_local_split";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn switch_blocks(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let brace = re(r"\s*\{");
    for m in re(r"\bswitch\s*\(").find_all(sl(clean, opening, closing)) {
        let Some(paren) = close(clean, opening + m[1].unwrap() - 1, '(', ')') else { continue };
        if paren == 0 {
            continue;
        }
        let Some(b) = brace.match_at(clean, paren) else { continue };
        let b_end = b[1].unwrap();
        if let Some(end) = close(clean, b_end - 1, '{', '}') {
            if end != 0 {
                out.push((b_end - 1, end));
            }
        }
    }
    out
}

fn regions(clean: &[char], block: (usize, usize)) -> Vec<(usize, usize)> {
    let (start, end) = block;
    let (mut cuts, mut depth, mut at) = (vec![], 0i32, start + 1);
    let leave = re(r"\b(?:return\b[^;{}]*|break)\s*;");
    let word = re(r"[\w]");
    while at < end {
        let ch = clean[at];
        if ch == '{' { depth += 1; }
        if ch == '}' { depth -= 1; }
        if depth == 0 {
            if let Some(m) = leave.match_at(clean, at) {
                if at == start + 1 || word.match_at(&clean[at - 1..at], 0).is_none() {
                    cuts.push(m[1].unwrap());
                    at = m[1].unwrap();
                    continue;
                }
            }
        }
        at += 1;
    }
    let mut spans = vec![];
    let mut begin = start + 1;
    for cut in cuts {
        spans.push((begin, cut));
        begin = cut;
    }
    if begin < end {
        spans.push((begin, end));
    }
    spans
}

/// `{name: (start, end, indent, kind)}` in first-declaration order, later duplicates replacing the value.
fn declared(clean: &[char], opening: usize, closing: usize) -> Vec<(String, (usize, usize, Text, Text))> {
    let mut names: Vec<(String, (usize, usize, Text, Text))> = vec![];
    let head = sl(clean, opening + 1, closing);
    let r = re(&format!(r"(?m)^([ \t]*)((?:unsigned\s+|signed\s+|register\s+)*(?:u8|s8|u16|s16|u32|s32|int|long|short|char|unsigned|f32|float))\s+({ID})\s*;"));
    for m in r.find_all(head) {
        let kind = grp(head, &m, 2).unwrap();
        if st(kind).contains("volatile") {
            continue;
        }
        let name = st(grp(head, &m, 3).unwrap());
        let val = (opening + 1 + m[0].unwrap(), opening + 1 + m[1].unwrap(), grp(head, &m, 1).unwrap().to_vec(), kind.to_vec());
        match names.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 = val,
            None => names.push((name, val)),
        }
    }
    names
}

type Plan = (String, usize, Text, Text, Vec<(usize, usize, usize, Vec<Vec<Option<usize>>>)>);

fn build(source: &[char], clean: &[char], chosen: &[&Plan]) -> Option<Text> {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for (var, declaration_end, indent, kind, used) in chosen.iter().map(|p| (&p.0, p.1, &p.2, &p.3, &p.4)) {
        for (number, (_, a, _b, mentions)) in used[1..].iter().enumerate() {
            let fresh = format!("{var}_{}", number + 2);
            if re(&format!(r"\b{fresh}\b")).search(clean, 0).is_some() {
                return None;
            }
            for m in mentions {
                edits.push((a + m[0].unwrap(), a + m[1].unwrap(), cs(&fresh)));
            }
            let mut t = cs("\n");
            t.extend(indent);
            t.extend(kind);
            t.extend(cs(&format!(" {fresh};")));
            edits.push((declaration_end, declaration_end, t));
        }
    }
    edits.sort();
    let mut new = source.to_vec();
    for (start, end, text) in edits.iter().rev() {
        let mut t = sl(&new, 0, *start).to_vec();
        t.extend(text);
        t.extend_from_slice(if *end <= new.len() { &new[*end..] } else { &[] });
        new = t;
    }
    Some(new)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let closing = (0..sp.1.min(clean.len())).rev().find(|&i| clean[i] == '}');
    let (Some(opening), Some(closing)) = (opening, closing) else { return vec![] };
    if closing < opening || rx(&[&cs(r"^\s*#")], MULTILINE).search(sl(&clean, sp.0, sp.1), 0).is_some() {
        return vec![];
    }
    let blocks = switch_blocks(&clean, opening, closing);
    if blocks.is_empty() {
        return vec![];
    }
    let mut regs: Vec<(usize, usize)> = vec![];
    for b in &blocks {
        regs.extend(regions(&clean, *b));
    }
    let region = sl(&clean, opening, closing);
    let mut labels: Vec<(String, usize)> = vec![];
    for m in re(&format!(r"(?m)^[ \t]*({ID})[ \t]*:(?!:)")).find_all(region) {
        let k = st(grp(region, &m, 1).unwrap());
        match labels.iter_mut().find(|(n, _)| *n == k) {
            Some(e) => e.1 = opening + m[0].unwrap(),
            None => labels.push((k, opening + m[0].unwrap())),
        }
    }
    let region_of = |pos: usize| regs.iter().position(|&(a, b)| a <= pos && pos < b);
    let mut entered: BTreeSet<Option<usize>> = BTreeSet::new();
    for m in re(&format!(r"\bgoto\s+({ID})\s*;")).find_all(region) {
        let k = st(grp(region, &m, 1).unwrap());
        let Some(&(_, target)) = labels.iter().find(|(n, _)| *n == k && k != "default") else { return vec![] };
        if region_of(opening + m[0].unwrap()) != region_of(target) {
            entered.insert(region_of(target));
        }
    }
    let decls = declared(&clean, opening, closing);
    let mut plans: Vec<Plan> = vec![];
    for (var, (_, declaration_end, indent, kind)) in &decls {
        if re(&format!(r"(?&)\s*{var}\b")).search(region, 0).is_some() {
            continue;
        }
        let mut used = vec![];
        for (index, &(a, b)) in regs.iter().enumerate() {
            let mentions = re(&format!(r"(?<![\w.>]){var}\b")).find_all(sl(&clean, a, b));
            if !mentions.is_empty() {
                used.push((index, a, b, mentions));
            }
        }
        let mut kept: Vec<_> = used.iter().take(1).cloned().collect();
        kept.extend(used.iter().skip(1).filter(|u| !entered.contains(&Some(u.0))).cloned());
        let used = kept;
        if used.len() < 2 {
            continue;
        }
        let eq = re(r"\s*=(?!=)");
        let ok = used.iter().all(|(_, a, _b, mentions)| {
            let f = &mentions[0];
            let e = a + f[1].unwrap();
            eq.match_at(sl(&clean, e, e + 4), 0).is_some()
        });
        if ok {
            plans.push((var.clone(), *declaration_end, indent.clone(), kind.clone(), used));
        }
    }
    let mut groups: Vec<Vec<&Plan>> = plans.iter().map(|p| vec![p]).collect();
    if plans.len() > 1 {
        groups.push(plans.iter().collect());
    }
    let mut out: Vec<(String, Text)> = vec![];
    for group in groups {
        if let Some(new) = build(source, &clean, &group) {
            if !new.is_empty() && new != source && !out.iter().any(|(_, t)| *t == new) {
                out.push((FAMILY.to_string(), new));
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "region_local_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

