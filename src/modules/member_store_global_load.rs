//! member_store_global_load.py: a store through a cast pointer that the target schedules after the next read of a plain
//! global, written as a store to a structure member. `variants(source, name, header)` is the only public function;
//! `None` means the Python raises (`int(off, 0)` on a decimal offset with a leading zero or a non-ASCII digit).
use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from};
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "member_store_global_load";
const LIMIT: usize = 8;

#[derive(Clone)]
struct Store {
    start: usize,
    end: usize,
    ind: Text,
    kind: Text,
    base: Text,
    off: Option<Text>,
    value: (usize, usize),
}

fn globals(source: &[char], header: &[char]) -> BTreeSet<Text> {
    let mut names = BTreeSet::new();
    let pattern = re_m(&format!(r"^\s*extern\s+([^;()\[\]{{}}=]+?)\b({IDENT})\s*;"));
    for text in [header, source] {
        for m in pattern.find_all(text) {
            names.insert(group(text, &m, 2).to_vec());
        }
    }
    names
}

fn next_statement(clean: &[char], i: usize, hi: usize) -> Text {
    let mut j = i;
    while j < hi && py_isspace(clean[j]) {
        j += 1;
    }
    let mut end = j;
    let mut depth = 0i64;
    let head = re(r"(?:if|while)\b");
    while end < hi {
        let c = clean[end];
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 && head.match_at(slice(clean, j, end), 0).is_some() {
                return slice(clean, j, end + 1).to_vec();
            }
        } else if ";{}".contains(c) && depth == 0 {
            return slice(clean, j, end).to_vec();
        }
        end += 1;
    }
    slice(clean, j, end).to_vec()
}

fn reads(statement: &[char], names: &BTreeSet<Text>) -> bool {
    re(&format!(r"(?<![\w.>&])({IDENT})\b(?!\s*\()")).find_all(statement).iter().any(|m| names.contains(group(statement, m, 1)))
}

fn sites(source: &[char], name: &[char], header: &[char]) -> Vec<Vec<Store>> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let names = globals(source, header);
    if names.is_empty() {
        return vec![];
    }
    let ty = format!(r"(?:u8|s8|u16|s16|u32|s32|f32|f64|int|short|char|float|double|unsigned(?:\s+(?:char|short|int))?|void\s*\*|{IDENT}\s*\*)");
    let store = re_m(&format!(
        r"^([ \t]*)\(\*\(\s*({ty})\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\(?\s*({IDENT})\s*\)?\s*(?:\+\s*(0x[0-9A-Fa-f]+|\d+)\s*)?\)\s*\)\s*=(?!=)([^;{{}}\n]*);[ \t]*\n"
    ));
    let stores: Vec<Store> = finditer(&store, clean, lo, hi)
        .iter()
        .map(|m| Store {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            ind: group(clean, m, 1).to_vec(),
            kind: group(clean, m, 2).to_vec(),
            base: group(clean, m, 3).to_vec(),
            off: m[8].map(|_| group(clean, m, 4).to_vec()),
            value: (m[10].unwrap(), m[11].unwrap()),
        })
        .collect();
    let mut sites = vec![];
    for (k, found) in stores.iter().enumerate() {
        if !reads(&next_statement(clean, found.end, hi), &names) {
            continue;
        }
        let mut run = vec![found.clone()];
        for prev in stores[..k].iter().rev() {
            if prev.end != run[0].start || prev.base != found.base {
                break;
            }
            run.insert(0, prev.clone());
        }
        sites.push(run);
    }
    sites
}

/// `int(off, 0) != 0` for the offsets the pattern admits; `None` where Python raises or reads a non-ASCII digit.
fn nonzero(off: &[char]) -> Option<bool> {
    if off.len() > 2 && off[0] == '0' && off[1] == 'x' {
        return Some(off[2..].iter().any(|&c| c != '0'));
    }
    if !off.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let any = off.iter().any(|&c| c != '0');
    if off.len() > 1 && off[0] == '0' && any {
        return None;
    }
    Some(any)
}

fn member(found: &Store, source: &[char]) -> Option<Text> {
    let off = found.off.clone().unwrap_or_else(|| cs("0"));
    let mut kind: Text = vec![];
    for w in found.kind.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !kind.is_empty() {
            kind.push(' ');
        }
        kind.extend_from_slice(w);
    }
    let pad = if nonzero(&off)? { format!("u8 pad[{}]; ", off.iter().collect::<String>()) } else { String::new() };
    let value = super::csource::strip(slice(source, found.value.0, found.value.1));
    let mut out = found.ind.clone();
    out.extend(cs(&format!("((struct {{ {pad}{} v; }} *)(", kind.iter().collect::<String>())));
    out.extend_from_slice(&found.base);
    out.extend(cs("))->v = "));
    out.extend_from_slice(value);
    out.extend(cs(";\n"));
    Some(out)
}

fn apply(source: &[char], stores: &[&Store]) -> Option<Text> {
    let mut out = source.to_vec();
    let mut unique: Vec<&Store> = vec![];
    for s in stores {
        if !unique.iter().any(|u| u.start == s.start) {
            unique.push(s);
        }
    }
    unique.sort_by_key(|s| s.start);
    for found in unique.iter().rev() {
        let mut next = slice(&out, 0, found.start).to_vec();
        next.extend(member(found, source)?);
        next.extend_from_slice(slice_from(&out, found.end));
        out = next;
    }
    Some(out)
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let sites = sites(source, name, header);
    let mut picks: Vec<Vec<&Store>> = vec![];
    let mut seen: Vec<Vec<usize>> = vec![];
    for run in sites.iter().take(LIMIT) {
        for pick in [vec![run.last().unwrap()], run.iter().collect::<Vec<_>>()] {
            let key: Vec<usize> = pick.iter().map(|m| m.start).collect();
            if !seen.contains(&key) {
                seen.push(key);
                picks.push(pick);
            }
        }
    }
    if sites.len() > 1 {
        picks.push(sites.iter().flatten().collect());
    }
    let mut out = vec![];
    for pick in &picks {
        out.push((cs(FAMILY), apply(source, pick)?));
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "member_store_global_load.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
