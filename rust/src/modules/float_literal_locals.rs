//! float_literal_locals.py: the float literals stored after a call, kept in locals assigned right after the call.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashSet;

type Text = Vec<char>;

const FAMILY: &str = "float_literal_locals";
const LIMIT: usize = 3;
const LITERAL: &str = r"-?\d+\.\d*(?:[eE][-+]?\d+)?f";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `re.finditer(pattern, text, pos, endpos)`.
fn finditer(re: &Regex, t: &[char], pos: usize, endpos: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    let (mut out, mut at, mut adv) = (vec![], pos, false);
    while at <= t.len() {
        let Some(c) = re.search_from(t, at, adv) else { break };
        let (s, e) = (c[0].unwrap(), c[1].unwrap());
        adv = e == s;
        at = e;
        out.push(c);
    }
    out
}

fn name(literal: &[char], taken: &mut HashSet<Text>) -> Text {
    let mut lit = literal.to_vec();
    while lit.last() == Some(&'f') {
        lit.pop();
    }
    let mapped: String = lit
        .iter()
        .map(|&c| match c {
            '.' => 'p',
            '-' => 'm',
            c => c,
        })
        .map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' })
        .collect();
    let base = format!("lit_{mapped}");
    let (mut nm, mut k) = (base.clone(), 2);
    while taken.contains(&cs(&nm)) {
        nm = format!("{base}_{k}");
        k += 1;
    }
    taken.insert(cs(&nm));
    cs(&nm)
}

/// `variants(source, name)`: proposals (at most 3): the locals after the call (result stored last), after it, and before it.
pub fn variants(source: &[char], func: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, func) else { return vec![] };
    let clean = blank(source);
    let call_re = rx(&[&cs(r"(?m)^(?P<indent>[ \t]*)(?:(?P<lhs>[^;\n{}]*?)\s=\s)?(?P<call>[A-Za-z_]\w*\s*\([^;\n]*\));[ \t]*$")], MULTILINE);
    let kw = rx(&[&cs(r"\s*(?:if|while|for|switch|return|else)\b")], 0);
    let stop = rx(&[&cs(r"[{}]|\b(?:if|while|for|do|switch|goto|return)\b")], 0);
    let store = rx(&[&cs(&format!(r"(?m)^(?P<head>[ \t]*[^;\n{{}}]*?=\s*)(?P<value>{LITERAL});[ \t]*$"))], MULTILINE);
    let id = rx(&[&cs(r"[A-Za-z_]\w*")], 0);
    let store_full = rx(&[&cs(&format!(r"(?:(?m)^(?P<head>[ \t]*[^;\n{{}}]*?=\s*)(?P<value>{LITERAL});[ \t]*$)\Z"))], MULTILINE);
    let _ = store;
    for call in finditer(&call_re, &clean, span.0, span.1) {
        let grp = |m: &[Option<usize>], t: &[char], n: usize| m[2 * n].map(|a| t[a..m[2 * n + 1].unwrap()].to_vec());
        let callt = grp(&call, &clean, 3).unwrap();
        if kw.match_at(&callt, 0).is_some() {
            continue;
        }
        let run_start = call[1].unwrap() + 1;
        let mut stores: Vec<(usize, usize, Vec<Option<usize>>, Text)> = vec![];
        let (mut scanned, mut at) = (0, run_start);
        while scanned < 30 && at < span.1 {
            let nl = clean[at.min(clean.len())..].iter().position(|&c| c == '\n').map(|p| p + at);
            let end = nl.unwrap_or(span.1);
            let line = &clean[at.min(clean.len())..end.max(at).min(clean.len())];
            if stop.search(line, 0).is_some() {
                break;
            }
            if let Some(h) = store_full.match_at(line, 0) {
                stores.push((at, end, h, line.to_vec()));
            }
            scanned += 1;
            at = end + 1;
        }
        let values: Vec<Text> = stores.iter().map(|(_, _, h, l)| l[h[4].unwrap()..h[5].unwrap()].to_vec()).collect();
        let distinct: Vec<Text> = {
            let mut d: Vec<Text> = vec![];
            for v in &values {
                if !d.contains(v) {
                    d.push(v.clone());
                }
            }
            d
        };
        if stores.len() < 3 || (distinct.len() == values.len() && values.len() < 2) {
            continue;
        }
        let mut taken: HashSet<Text> =
            id.find_all(&clean[span.0..span.1]).iter().map(|m| clean[span.0..span.1][m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let names: Vec<(Text, Text)> = distinct.iter().map(|v| (v.clone(), name(v, &mut taken))).collect();
        let lookup = |v: &Text| names.iter().find(|(k, _)| k == v).unwrap().1.clone();
        let mut text = source.to_vec();
        for (start, end, h, l) in stores.iter().rev() {
            let head = &l[h[2].unwrap()..h[3].unwrap()];
            let v = l[h[4].unwrap()..h[5].unwrap()].to_vec();
            let new = join(&[head, &lookup(&v), &cs(";")]);
            let s0 = (*start).min(text.len());
            let e0 = (*end).min(text.len());
            text = join(&[&text[..s0], &new, &text[e0..]]);
        }
        let indent = grp(&call, &clean, 1).unwrap();
        let mut assigns: Text = vec![];
        for (v, n) in &names {
            assigns.extend(join(&[&indent, n, &cs(" = "), v, &cs(";\n")]));
        }
        let (call_start, call_end) = (call[0].unwrap(), call[1].unwrap() + 1);
        let opening = clean[span.0..].iter().position(|&c| c == '{').map(|p| p as isize + span.0 as isize).unwrap_or(-1);
        let declaration_line = {
            // text.find('\n', opening) + 1, with a negative start counted from the end as Python does
            let from = if opening < 0 { (text.len() as isize + opening).max(0) as usize } else { opening as usize };
            text.iter().skip(from).position(|&c| c == '\n').map_or(0, |p| p + from + 1)
        };
        let mut declared: Text = vec![];
        for (_, n) in &names {
            declared.extend(join(&[&cs("  f32 "), n, &cs(";\n")]));
        }
        let at_c = |t: &[char], i: usize| (t[..i.min(t.len())].to_vec(), t[i.min(t.len())..].to_vec());
        let ins = |t: &[char], i: usize, x: &[char]| {
            let (a, b) = at_c(t, i);
            join(&[&a, x, &b])
        };
        let after = ins(&text, call_end, &assigns);
        let before = ins(&text, call_start, &assigns);
        let mut results: Vec<Text> = vec![];
        let mut declared_split: Text = vec![];
        let lhs = grp(&call, &clean, 2).filter(|l| !l.is_empty());
        if let Some(lhs) = &lhs {
            let temp = name(&cs("r"), &mut taken);
            let split = join(&[
                &text[..call_start.min(text.len())],
                &indent,
                &temp,
                &cs(" = "),
                &callt,
                &cs(";\n"),
                &assigns,
                &indent,
                lhs,
                &cs(" = "),
                &temp,
                &cs(";\n"),
                &text[call_end.min(text.len())..],
            ]);
            results.push(split);
            declared_split = join(&[&declared, &cs("  f32 "), &temp, &cs(";\n")]);
        }
        results.push(after);
        results.push(before);
        let mut out: Vec<Text> = vec![];
        for (index, variant) in results.iter().enumerate() {
            let extra = if lhs.is_some() && index == 0 { &declared_split } else { &declared };
            let v = ins(variant, declaration_line, extra);
            if !out.contains(&v) {
                out.push(v);
            }
        }
        return out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect();
    }
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_literal_locals.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
