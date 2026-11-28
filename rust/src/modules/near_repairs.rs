//! near_repairs.py: bounded local hypotheses for nearly matched code (address aliases, unused byte padding, store order, pad pairs).
use super::csource::{blank, find};
use super::mips_addresses::addresses;
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

type Edit = (usize, usize, Vec<char>);

fn apply(source: &[char], edits: &[Edit], proposals: &mut Vec<Vec<char>>) {
    let mut ordered = edits.to_vec();
    ordered.sort();
    if ordered.windows(2).any(|w| w[0].1 > w[1].0) { return; }
    let mut text = source.to_vec();
    for (a, b, v) in ordered.iter().rev() {
        text = join(&[&text[..*a], v, &text[*b..]]);
    }
    if text != source && !proposals.contains(&text) { proposals.push(text); }
}

fn pyhex(v: i64) -> String { if v < 0 { format!("-0x{:x}", -(v as i128)) } else { format!("0x{:x}", v) } }

fn big(t: &[char]) -> i128 {
    let s: String = t.iter().collect();
    let (digits, radix) = match s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) { Some(h) => (h.to_string(), 16), None => (s.clone(), 10) };
    i128::from_str_radix(&digits, radix).unwrap_or(i128::MAX / 4)
}

/// `variants(source, name, arch, asm='')`. `None`: `addresses` could not read the asm exactly (arch mips only).
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<Vec<char>>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let (bl, bh) = (opening + 1, sp.1.saturating_sub(1));
    let body = if bl < bh { &clean[bl..bh] } else { &clean[0..0] };
    if body.contains(&'#') { return Some(vec![]); }
    let offset = opening + 1;
    let mut proposals: Vec<Vec<char>> = vec![];
    let is_mips = arch == cs("mips").as_slice();
    let mut address_edits: Vec<Edit> = vec![];
    if is_mips {
        let targets = addresses(asm)?;
        let mut edits: Vec<Edit> = vec![];
        let pre = &clean[..opening];
        let ext = rx(&[&cs(r"\bextern\s+((?:s32|u32|char|u8|s8|void)(?:\s*\*)?)\s*(D_[0-9A-Fa-f]{8})\s*;")], 0);
        let loads: Vec<(Vec<char>, Vec<char>)> = ext.find_all(pre).iter().map(|c| (grp(pre, c, 2).unwrap().to_vec(), grp(pre, c, 1).unwrap().to_vec())).collect();
        let arr = rx(&[&cs(r"\bextern\s+(?:char|u8|s8)\s+(D_[0-9A-Fa-f]{8})\[\s*\]\s*;")], 0);
        let arrays: BTreeSet<Vec<char>> = arr.find_all(pre).iter().map(|c| grp(pre, c, 1).unwrap().to_vec()).collect();
        let addr = rx(&[&cs(r"\b(?:0x[0-9A-Fa-f]{8}|D_[0-9A-Fa-f]{8})\b")], 0);
        for m in addr.find_all(body) {
            let (s, e) = span(&m, 0);
            let tok = &body[s..e];
            let old = i64::from_str_radix(&tok[2..].iter().collect::<String>(), 16).unwrap();
            if targets.contains(&old) { continue; }
            let nearby: Vec<i64> = targets.iter().copied().filter(|&v| { let d = (v as i128 - old as i128).abs(); d == 65536 || (0 < d && d <= 16) }).collect();
            if nearby.len() != 1 { continue; }
            let new = nearby[0];
            let value: Vec<char> = if tok.starts_with(&['D', '_']) {
                if arrays.contains(tok) {
                    let d = new - old;
                    cs(&format!("({}{}{})", tok.iter().collect::<String>(), if d >= 0 { "+" } else { "-" }, d.abs()))
                } else if let Some((_, ty)) = loads.iter().rev().find(|(n, _)| n.as_slice() == tok) {
                    cs(&format!("(*({} *){})", ty.iter().collect::<String>(), pyhex(new)))
                } else { continue; }
            } else { cs(&pyhex(new)) };
            let edit = (offset + s, offset + e, value);
            apply(source, &[edit.clone()], &mut proposals);
            edits.push(edit);
        }
        address_edits = edits.clone();
        if edits.len() > 1 { apply(source, &edits, &mut proposals); }
    }

    // unreferenced byte padding
    let padre = rx(&[&cs(r"^\s*(?:char|u8|s8)\s+((?:pad|padding)\w*)\s*\[\s*(?:0x[\da-fA-F]+|\d+)\s*\]\s*;")], MULTILINE);
    for m in padre.find_all(body) {
        let word = rx(&[&cs(r"\b"), &escape(grp(body, &m, 1).unwrap()), &cs(r"\b")], 0);
        if word.find_all(body).len() == 1 {
            let (s, e) = span(&m, 0);
            apply(source, &[(offset + s, offset + e, vec![])], &mut proposals);
        }
    }

    // store runs in a local aggregate
    let localre = rx(&[&cs(r"^\s*(?!(?:volatile|const|return)\b)(?:struct\s+)?[A-Za-z_]\w*\s+([A-Za-z_]\w*)\s*;")], MULTILINE);
    let local: BTreeSet<Vec<char>> = localre.find_all(body).iter().map(|c| grp(body, c, 1).unwrap().to_vec()).collect();
    let store = rx(&[&cs(r"((\w+)(?:\.\w+|\[\d+\])+)\s*=\s*([^;{}]+);")], 0);
    let impure = rx(&[&cs(r"\b\w+\s*\(|\*|->|\bvolatile\b|\+\+|--|=")], 0);
    let trivial = rx(&[&cs(r"\b\w+\s*=\s*\w+\s*;")], 0);
    let mut runs: Vec<Vec<Vec<Option<usize>>>> = vec![];
    let (mut current, mut last): (Vec<Vec<Option<usize>>>, usize) = (vec![], 0);
    for m in store.find_all(body) {
        let (s, e) = span(&m, 0);
        let between = &body[last..s];
        let pure = impure.search(grp(body, &m, 3).unwrap(), 0).is_none();
        let gap = strip(&sub(&trivial, &[], between, 0)).is_empty();
        if !gap {
            if current.len() > 1 { runs.push(current.clone()); }
            current = vec![];
        }
        if local.contains(grp(body, &m, 2).unwrap()) && pure { current.push(m.clone()); } else { current = vec![]; }
        last = e;
    }
    if current.len() > 1 { runs.push(current); }
    for run in runs.iter().take(2) {
        let lhs = |m: &Vec<Option<usize>>| grp(body, m, 1).unwrap();
        let distinct: BTreeSet<&[char]> = run.iter().map(|m| lhs(m)).collect();
        if run.len() > 8 || distinct.len() != run.len() { continue; }
        if run.iter().any(|a| run.iter().any(|b| find_sub(grp(body, b, 3).unwrap(), lhs(a), 0).is_some())) { continue; }
        for reverse in [false, true] {
            let base = |m: &Vec<Option<usize>>| -> Vec<char> { let l = lhs(m); l.iter().take_while(|&&c| c != '[').copied().collect() };
            let mut groups: Vec<Vec<char>> = run.iter().map(base).collect::<BTreeSet<_>>().into_iter().collect();
            if reverse { groups.reverse(); }
            let mut ordered: Vec<&Vec<Option<usize>>> = run.iter().collect();
            ordered.sort_by(|a, b| {
                let ka = (groups.iter().position(|g| *g == base(a)).unwrap(), lhs(a).to_vec());
                let kb = (groups.iter().position(|g| *g == base(b)).unwrap(), lhs(b).to_vec());
                ka.cmp(&kb)
            });
            let edits: Vec<Edit> = run.iter().zip(ordered.iter()).map(|(a, b)| {
                let (as_, ae) = span(a, 0);
                let (bs, be) = span(b, 0);
                (offset + as_, offset + ae, source[offset + bs..offset + be].to_vec())
            }).collect();
            apply(source, &edits, &mut proposals);
        }
    }

    // candidate-local byte padding pairs
    let arch_s: String = arch.iter().collect();
    let flagged = rx(&[&cs(r"\b(?:packed|union|pragma)\b")], 0).search(&clean, 0).is_some();
    if matches!(arch_s.as_str(), "mips" | "ppc" | "arm" | "thumb" | "x86") && !flagged {
        let pair = rx(&[&cs(r"\b(?:u8|char|s8)\s+pad\w*\[(0x[0-9A-Fa-f]+|\d+)\]\s*;\s*(?:s16|u16|short)\s+\w+\s*;\s*(?:u8|char|s8)\s+pad\w*\[(0x[0-9A-Fa-f]+|\d+)\]")], 0);
        let bias = rx(&[&cs(r"\(\s*(?:u8|char)\s*\*\s*\)\s*(\w+)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)")], 0).search(body, 0);
        let pre = &clean[..opening];
        if let Some(m) = pair.find_all(pre).first() {
            let (a, b) = (big(grp(pre, m, 1).unwrap()), big(grp(pre, m, 2).unwrap()));
            for delta in [-8i128, 8] {
                let (x, y) = (a + delta, b - delta);
                if x.min(y) <= 0 || x.max(y) > 4096 { continue; }
                let (s1, e1) = span(m, 1);
                let (s2, e2) = span(m, 2);
                let edits: Vec<Edit> = vec![(s1, e1, cs(&x.to_string())), (s2, e2, cs(&y.to_string()))];
                apply(source, &edits, &mut proposals);
                if let Some(bm) = &bias {
                    let (bs, be) = span(bm, 0);
                    let mut more = edits.clone();
                    more.push((offset + bs, offset + be, join(&[&cs("(u8 *)"), grp(body, bm, 1).unwrap()])));
                    if is_mips { more.extend(address_edits.iter().cloned()); }
                    apply(source, &more, &mut proposals);
                }
            }
        }
    }
    proposals.truncate(16);
    Some(proposals)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "near_repairs.variants" => {
            let asm = if a.len() > 3 { text(a[3]) } else { vec![] };
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &asm) else { return Some("ni".into()) };
            Some(list(&r, |t| s(t)))
        }
        _ => None,
    }
}
