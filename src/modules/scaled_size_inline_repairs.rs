//! scaled_size_inline_repairs.py: `size *= 8;` written back into its variable versus the scale left at each use, and
//! repeated unsigned offset expressions written as one inline helper. Complete; `None` (`ni`) where Python's `int(x, 0)`
//! raises (a literal with leading zeros) or a literal does not fit an `i128`.
use super::compiler_phase_repairs::fresh;
use super::csource::{find, sub};
use super::integer_repair_support::{edit, integer, view, View};
use super::pattern_repairs::{finditer, group, re, re_m, slice};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "scaled_size_inline";
const SCALED_OFFSET: &str = "repeated_scaled_offset_helper";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_scaled_offset_helpers(source, name, part, limit)`.
fn scaled_offset_helpers(source: &[char], name: &[char], part: &View, limit: usize) -> Option<Vec<(String, Text)>> {
    let body = part.body();
    let offset = re(&format!(
        r"\(\s*\(\s*\(\s*([A-Za-z_]\w*)\s*\[\s*({NUMBER})\s*\]\s*>>\s*({NUMBER})\s*\)\s*\*\s*({NUMBER})\s*\)\s*\+\s*({NUMBER})\s*\)"
    ));
    let leading_zero = [cs(r"0[0-9]+")];
    let mut matches: Vec<((i128, i128, i128), Vec<Vec<Option<usize>>>)> = vec![];
    for m in offset.find_all(body) {
        let mut key: Vec<i128> = vec![];
        for g in [3, 4, 5] {
            let t = group(body, &m, g);
            if fullmatch(&[&leading_zero[0]], 0, t).is_none() {
                key.push(integer(t)?);
            }
        }
        if key.len() != 3 || !(0 < key[0] && key[0] < 32) || !(1 < key[1] && key[1] <= 0xffffffff) || key[2] > 0xffffffff {
            continue;
        }
        let array = esc(group(body, &m, 1));
        let declarations = re_m(&format!(r"^[ \t]*(?:u32|unsigned(?:\s+int)?)\s+{array}\s*\[\s*{NUMBER}\s*\]\s*;")).find_all(body);
        if declarations.len() != 1 || declarations[0][0].unwrap() >= m[0].unwrap() {
            continue;
        }
        let declaration = &declarations[0];
        let prefix = &body[..declaration[0].unwrap()];
        if prefix.iter().filter(|&&c| c == '{').count() != prefix.iter().filter(|&&c| c == '}').count() {
            continue;
        }
        let shadow = format!(r"(?:^|[;{{}}(])\s*(?!(?:if|while|switch|return|for)\b)(?:[A-Za-z_]\w*\s+)+[*\s(]*{array}\b\s*(?:[\[;,=)]|$)");
        let other = format!(r"(?:^|[;{{}}(])\s*(?!(?:if|while|switch|return|for)\b)(?:[A-Za-z_]\w*\s+)+[^;{{}}\n]+,\s*[*\s(]*{array}\b");
        let rest = &body[declaration[1].unwrap()..];
        if re(&shadow).search(rest, 0).is_some()
            || re(&other).search(rest, 0).is_some()
            || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{array}|u32)\b")).search(source, 0).is_some()
        {
            continue;
        }
        let k = (key[0], key[1], key[2]);
        match matches.iter_mut().find(|(kk, _)| *kk == k) {
            Some((_, v)) => v.push(m),
            None => matches.push((k, vec![m])),
        }
    }
    let mut result = vec![];
    for ((shift, stride, bias), sites) in &matches {
        if sites.len() < 2 {
            continue;
        }
        let helper = fresh(source, &[], "repair_scaled_offset");
        let text = cs(&format!("static inline unsigned int {helper}(unsigned int value)\n{{\n  return ((value >> {shift}) * {stride}U) + {bias}U;\n}}\n\n"));
        let base = part.opening + 1;
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        for m in sites {
            let mut r = cs(&format!("{helper}("));
            r.extend_from_slice(group(body, m, 1));
            r.push('[');
            r.extend_from_slice(group(body, m, 2));
            r.extend(cs("])"));
            edits.push((base + m[0].unwrap(), base + m[1].unwrap(), r));
        }
        let start = find(source, name).unwrap().0;
        edits.push((start, start, text));
        result.push((SCALED_OFFSET.to_string(), edit(source, &edits)));
    }
    result.truncate(limit);
    Some(result)
}

/// `variants(source, name, limit=4)`.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let base = part.opening + 1;
    let body = part.body();
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    let mut locals: Vec<Text> = vec![];
    for m in re_m(r"^[ \t]*(?:[su](?:8|16|32)|int|unsigned(?:\s+int)?)\s+(\w+)\s*;").find_all(body) {
        let l = group(body, &m, 1).to_vec();
        if seen.insert(l.clone()) {
            locals.push(l);
        }
    }
    for local in &locals {
        let l = esc(local);
        let statement = re_m(&format!(
            r"^[ \t]*{l}\s*(?:\*=\s*({NUMBER})|<<=\s*({NUMBER})|=\s*{l}\s*\*\s*({NUMBER})|=\s*{l}\s*<<\s*({NUMBER}))\s*;[ \t]*\n"
        ));
        let hits = statement.find_all(body);
        if hits.len() != 1 {
            continue;
        }
        let hit = &hits[0];
        let before = &body[..hit[0].unwrap()];
        let depth = before.iter().filter(|&&c| c == '{').count() as i64 - before.iter().filter(|&&c| c == '}').count() as i64;
        if depth != 0 {
            continue;
        }
        let pick = |a: usize, b: usize| -> Option<Text> {
            if hit[2 * a].is_some() { Some(group(body, hit, a).to_vec()) } else if hit[2 * b].is_some() { Some(group(body, hit, b).to_vec()) } else { None }
        };
        let (factor, shift) = (pick(1, 3), pick(2, 4));
        let text = match (&factor, &shift) {
            (Some(f), _) => format!("{} * {}", st(local), st(f)),
            (None, Some(s)) => format!("{} << {}", st(local), st(s)),
            _ => unreachable!(),
        };
        let small = |t: &[char], bound: u128| -> Option<bool> { int0(t).ok().map(|v| v.is_some_and(|v| v < bound)) };
        if let Some(f) = &factor {
            match small(f, 2) {
                None => return None,
                Some(true) => continue,
                _ => {}
            }
        }
        if let Some(s) = &shift {
            match small(s, 1) {
                None => return None,
                Some(true) => continue,
                _ => {}
            }
        }
        let hend = hit[1].unwrap();
        let rest = &body[hend..];
        let reads = finditer(&re(&format!(r"(?<![\w.>]){l}\b")), rest, 0, rest.len());
        if reads.len() < 2
            || re(&format!(r"(?<![*\w]){l}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|\b{l}\s*(?:\+\+|--)|(?:\+\+|--)\s*{l}\b|(?&)\s*{l}\b")).search(rest, 0).is_some()
        {
            continue;
        }
        if re(&format!(r"\w\s*\([^;]*(?<![\w.>]){l}\b")).search(rest, 0).is_none() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> = vec![(base + hit[0].unwrap(), base + hend, vec![])];
        for r in &reads {
            edits.push((base + hend + r[0].unwrap(), base + hend + r[1].unwrap(), cs(&format!("({text})"))));
        }
        result.push((FAMILY.to_string(), edit(source, &edits)));
        let cast = re(&format!(r"\((?:unsigned short|u16)\)\s*\(([^;()]*(?<![\w.>]){l}\b[^;()]*)\)"));
        for c in cast.find_all(rest) {
            let start = base + hend + c[0].unwrap();
            let stop = base + hend + c[1].unwrap();
            let mut kept: Vec<(usize, usize, Text)> = edits.iter().filter(|e| !(start <= e.0 && e.0 < stop)).cloned().collect();
            let mut inner = cs("(");
            inner.extend(sub(&re(&format!(r"(?<![\w.>]){l}\b")), group(rest, &c, 1), &cs(&format!("({text})"))));
            inner.push(')');
            kept.push((start, stop, inner));
            result.push((FAMILY.to_string(), edit(source, &kept)));
        }
    }
    let mut all = scaled_offset_helpers(source, name, &part, limit)?;
    all.extend(result);
    all.truncate(limit);
    Some(all)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_size_inline_repairs.variants" => {
            let limit = int(a[2]);
            if limit < 0 {
                return Some("ni".to_string());
            }
            Some(variants(&text(a[0]), &text(a[1]), limit as usize).map_or("ni".to_string(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
