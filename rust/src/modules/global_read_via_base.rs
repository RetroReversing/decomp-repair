//! global_read_via_base.py: a plain global read through the nearer global the target's base register holds.
use super::csource::sub;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, lstrip, rstrip, span};
use super::wave5_l_util::*;
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use crate::scan::py_isspace;

const LIMIT: usize = 12;
const REACH: u64 = 0x100;
const FAMILY: &str = "global_read_via_base";
const SCALARS: [&str; 12] = ["s8", "u8", "s16", "u16", "s32", "u32", "int", "char", "short", "long", "unsigned", "signed"];

type Decls = Vec<(Text, (Text, bool))>;

fn rxf(p: &str, flags: u32) -> Regex {
    rx(&[&cs(p)], flags)
}

/// `_declared(text)`: name -> (type text, is an array), the first declaration of a name winning.
fn declared(t: &[char]) -> Decls {
    let ext = rxf(
        &format!(
            r"^[ \t]*(?:extern[ \t]+)?((?:(?:const|volatile|unsigned|signed)[ \t]+)*{IDENT})[ \t]+(D_[0-9A-Fa-f]{{8}})[ \t]*(\[[^\]\n]*\])?[ \t]*;"
        ),
        MULTILINE,
    );
    let mut found: Decls = vec![];
    for hit in finditer(&ext, t, 0, t.len()) {
        let ty = group(t, &hit, 1);
        let ts: String = ty.iter().collect();
        if ["return", "goto", "typedef"].contains(&ts.as_str()) {
            continue;
        }
        let nm = group(t, &hit, 2).to_vec();
        if found.iter().any(|(n, _)| *n == nm) {
            continue;
        }
        let words: Vec<Text> = split_ws(ty);
        found.push((nm, (words.join(&' '), hit[6].is_some())));
    }
    found
}

fn split_ws(t: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    let mut cur: Text = vec![];
    for &c in t {
        if py_isspace(c) {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// `_reads(clean, part, name)`.
fn reads(clean: &[char], part: &View, name: &[char]) -> Vec<(usize, usize)> {
    let r = rxf(&format!(r"\b{}\b", esc(name)), 0);
    let region = &clean[part.opening..part.end];
    let mut uses = vec![];
    for hit in finditer(&r, region, 0, region.len()) {
        let (start, end) = (part.opening + hit[0].unwrap(), part.opening + hit[1].unwrap());
        let before_all = rstrip(&clean[..start]);
        let before = &before_all[before_all.len().saturating_sub(2)..];
        let last = before.last().copied();
        if last == Some('.') || last == Some('&') || before == ['-', '>'] || lstrip(&clean[end..]).first() == Some(&'[') {
            continue;
        }
        uses.push((start, end));
    }
    uses
}

fn dname(n: &[char]) -> u64 {
    let s: String = n[2..].iter().collect();
    u64::from_str_radix(&s, 16).unwrap()
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut types = declared(&clean[..part.opening]);
    let stripped = sub(&rxf(r"/\*.*?\*/|//[^\n]*", DOTALL), header, &[]);
    for (n, v) in declared(&stripped) {
        match types.iter_mut().find(|(k, _)| *k == n) {
            Some(slot) => slot.1 = v,
            None => types.push((n, v)),
        }
    }
    let lookup = |n: &[char]| types.iter().find(|(k, _)| k == n).map(|(_, v)| v.clone());
    let body = &clean[part.opening..part.end];
    let dn = rxf(r"\bD_[0-9A-Fa-f]{8}\b", 0);
    let mut named: Vec<Text> = vec![];
    for m in finditer(&dn, body, 0, body.len()) {
        let t = group(body, &m, 0).to_vec();
        if !named.contains(&t) {
            named.push(t);
        }
    }
    named.retain(|n| lookup(n).is_some());
    let mut result = vec![];
    for target in &named {
        let (kind, array) = lookup(target).unwrap();
        let ok = split_ws(&kind).iter().all(|w| SCALARS.contains(&w.iter().collect::<String>().as_str()));
        if array || !ok {
            continue;
        }
        let uses = reads(clean, &part, target);
        let address = dname(target);
        let mut bases: Vec<(u64, Text)> = named
            .iter()
            .filter(|n| *n != target)
            .filter_map(|n| {
                let d = address.wrapping_sub(dname(n));
                if address > dname(n) && d <= REACH { Some((d, n.clone())) } else { None }
            })
            .collect();
        bases.sort();
        for (offset, base) in bases {
            let start: Text = if lookup(&base).unwrap().1 { base.clone() } else { let mut t = cs("&"); t.extend(base.clone()); t };
            let mut text = cs("(*(");
            text.extend(kind.clone());
            text.extend(cs(" *)((s8 *)"));
            text.extend(start);
            text.extend(cs(&format!(" + 0x{offset:X}))")));
            let mut groups: Vec<Vec<(usize, usize)>> = uses.iter().map(|u| vec![*u]).collect();
            if uses.len() > 1 {
                groups.push(uses.clone());
            }
            for g in groups {
                let edits: Vec<_> = g.iter().map(|&(a, b)| (a, b, text.clone())).collect();
                result.push((FAMILY.to_string(), edit(source, &edits)));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_read_via_base.variants" => Some(answer(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        _ => None,
    }
}
