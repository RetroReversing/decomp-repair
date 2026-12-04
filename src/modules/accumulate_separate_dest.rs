//! accumulate_separate_dest.py: a commutative accumulate written into a separate destination. Complete for every
//! argument (the shift-pair-return follow-up comes from the Rust twin of `shift_pair_return_cast`).
use super::csource::{find_char, sub};
use super::integer_repair_support::{decl_regex, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span, Edit};
use super::shift_pair_return_cast;
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "accumulate_separate_dest";
const LIMIT: usize = 8;
const OPS: &str = r"[+*&|^]";

fn binary(expr: &[char]) -> bool {
    let pat = re(r"\([^()]*\)|\[[^\[\]]*\]");
    let mut flat = expr.to_vec();
    loop {
        let inner = sub(&pat, &flat, &[]);
        if inner == flat { break; }
        flat = inner;
    }
    re(r"[-+*/%&|^<>=?:!~,]").search(&flat, 0).is_some()
}

fn paren(expr: &[char]) -> Text {
    if fullmatch(&[&cs(r"[\w.]+(?:\((?:[^()]|\([^()]*\))*\))?")], 0, expr).is_some() { expr.to_vec() } else { [cs("("), expr.to_vec(), cs(")")].concat() }
}

struct Site { start: usize, end: usize, acc: Text, op: Text, expr: Text }

fn sites(clean: &[char], start: usize, end: usize, accs: &[(Text, (Text, usize))]) -> Vec<Site> {
    let compound = re(&format!(r"(?<=[;{{}}])\s*(?P<acc>{IDENT})\s*(?P<op>{OPS})=\s*(?P<e>[^;{{}}]+?)\s*;"));
    let left = re(&format!(r"(?<=[;{{}}])\s*(?P<acc>{IDENT})\s*=(?!=)\s*(?P=acc)\s*(?P<op>{OPS})\s*(?P<e>[^;{{}}]+?)\s*;"));
    let right = re(&format!(r"(?<=[;{{}}])\s*(?P<acc>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+?)\s*(?P<op>{OPS})\s*(?P=acc)\s*;"));
    let mut found: Vec<(usize, Site)> = vec![];
    for (pattern, kind) in [(&compound, 'c'), (&left, 'l'), (&right, 'r')] {
        let (ga, go, ge) = (pattern.names["acc"], pattern.names["op"], pattern.names["e"]);
        for hit in finditer(pattern, clean, start, end) {
            let acc = group(clean, &hit, ga).to_vec();
            let expr = super::csource::strip(group(clean, &hit, ge)).to_vec();
            if !accs.iter().any(|(k, _)| *k == acc) { continue; }
            let a: String = escape(&acc).iter().collect();
            if re(&format!(r"(?<![\w.>]){a}\b")).search(&expr, 0).is_some() { continue; }
            if re(r"[^=!<>]=[^=]|\+\+|--").search(&expr, 0).is_some() { continue; }
            if kind != 'c' && binary(&expr) { continue; }
            let key = span(&hit, ga).0;
            let site = Site { start: key, end: span(&hit, 0).1, acc, op: group(clean, &hit, go).to_vec(), expr };
            match found.iter_mut().find(|(k, _)| *k == key) { Some(slot) => slot.1 = site, None => found.push((key, site)) }
        }
    }
    found.sort_by_key(|(k, _)| *k);
    found.into_iter().map(|(_, s)| s).collect()
}

/// `variants(source, name)`; `None` only if the declaration-block scan would never end in Python either.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let first = (find_char(source, '\n', part.opening) + 1) as usize;
    let (mut block_end, mut at) = (first, first);
    let plain = cs(r"[ \t]*(?:unsigned |signed |struct |const )*\w+[ \t*]+\**\w+(?:\[\w*\])?[ \t]*;[ \t]*$");
    let mut guard = 0usize;
    while at < part.end {
        guard += 1;
        if guard > source.len() + 8 { return None; }
        let le = find_char(source, '\n', at);
        let line = slice(source, at, if le >= 0 { le as usize } else { part.end });
        if fullmatch(&[&plain], 0, line).is_some() {
            block_end = (le + 1) as usize;
            at = block_end;
        } else if super::csource::strip(line).is_empty() {
            at = (le + 1) as usize;
        } else { break; }
    }
    let decl = decl_regex();
    let mut accs: Vec<(Text, (Text, usize))> = vec![];
    for h in finditer(&decl, clean, first, block_end) {
        let n = group(clean, &h, 2).to_vec();
        let v = (group(clean, &h, 1).to_vec(), h[1].unwrap());
        match accs.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = v, None => accs.push((n, v)) }
    }
    if accs.is_empty() { return Some(vec![]); }
    let mut sites = sites(clean, block_end, part.end, &accs);
    sites.truncate(LIMIT);
    if sites.is_empty() { return Some(vec![]); }
    let mut taken: Vec<Text> = vec![];
    for m in re(IDENT).find_all(clean) { taken.push(clean[m[0].unwrap()..m[1].unwrap()].to_vec()); }
    let mut names: Vec<Text> = vec![];
    for (number, site) in sites.iter().enumerate() {
        let mut fresh = [cs("sep_"), site.acc.clone(), if number > 0 { cs(&number.to_string()) } else { vec![] }].concat();
        while taken.contains(&fresh) { fresh.push('_'); }
        taken.push(fresh.clone());
        names.push(fresh);
    }
    let indent: Text = { let t: Text = slice_from(source, first).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect(); if t.is_empty() { cs("  ") } else { t } };
    let build = |chosen: &[usize], swapped: bool, end: bool| -> Text {
        let mut edits: Vec<Edit> = vec![];
        for &number in chosen {
            let s = &sites[number];
            let nm = &names[number];
            let e = paren(&s.expr);
            let mut text: Text = nm.clone();
            text.extend(cs(" = "));
            if swapped { text.extend_from_slice(&s.acc); text.push(' '); text.extend_from_slice(&s.op); text.push(' '); text.extend(e); }
            else { text.extend(e); text.push(' '); text.extend_from_slice(&s.op); text.push(' '); text.extend_from_slice(&s.acc); }
            text.extend(cs("; "));
            text.extend_from_slice(&s.acc);
            text.extend(cs(" = "));
            text.extend_from_slice(nm);
            text.push(';');
            edits.push((s.start, s.end, text));
            let info = &accs.iter().find(|(k, _)| *k == s.acc).unwrap().1;
            let mut decl_text: Text = indent.clone();
            decl_text.extend_from_slice(&info.0);
            decl_text.push(' ');
            decl_text.extend_from_slice(nm);
            decl_text.extend(cs(";\n"));
            if !end {
                let after = (find_char(source, '\n', info.1) + 1) as usize;
                edits.push((after, after, decl_text));
            } else {
                edits.push((block_end, block_end, decl_text));
            }
        }
        edit(source, &edits)
    };
    let mut out: Vec<Text> = vec![];
    let mut add = |result: Text, out: &mut Vec<Text>| { if result != source && !out.contains(&result) { out.push(result); } };
    let everyone: Vec<usize> = (0..sites.len()).collect();
    for swapped in [false, true] {
        for &number in &everyone { add(build(&[number], swapped, false), &mut out); }
        if everyone.len() > 1 { add(build(&everyone, swapped, false), &mut out); }
    }
    for together in out.clone() {
        for (_, tail) in shift_pair_return_cast::variants(&together, name) { add(tail, &mut out); }
    }
    add(build(&everyone, false, true), &mut out);
    let _: Option<&Regex> = None;
    Some(out.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "accumulate_separate_dest.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
