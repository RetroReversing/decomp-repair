//! mask_local_twice_set.py: a word cleared with a mask too wide for `andi`, the mask staged in a block local that the `and` sets again.
//!
//! `None` (keep the Python): a decimal mask with a leading zero (Python's `int(k, 0)` raises) or one that does not fit an `i128`.
use super::csource::strip;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "mask_local_twice_set";
const LIMIT: usize = 6;
const LOCAL: &str = "andMask";

fn no_space(t: &[char]) -> Text {
    t.iter().copied().filter(|c| !c.is_whitespace() && !matches!(c, '\u{1c}' | '\u{1d}' | '\u{1e}' | '\u{1f}')).collect()
}

/// `_wide(k)`; `None` when Python's `int(k, 0)` would raise.
fn wide(k: &[char]) -> Option<bool> {
    let k = no_space(k);
    if k[0] == '-' || k[0] == '~' {
        return Some(true);
    }
    let value = if k.len() > 1 && k[0] == '0' && (k[1] == 'x' || k[1] == 'X') {
        py_int(&k[2..], 16)?
    } else {
        if k.len() > 1 && k[0] == '0' && k.iter().any(|&c| c != '0') {
            return None;
        }
        py_int(&k, 10)?
    };
    Some(value > 0xFFFF)
}

fn sites(source: &[char], name: &[char]) -> Option<Vec<Vec<Option<usize>>>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end - 1);
    if re(&format!(r"\b{LOCAL}\b")).search(slice(clean, lo, hi), 0).is_some() {
        return Some(vec![]);
    }
    let site = re_m(
        r"^([ \t]*)([^;{}\n=]+?)\s*&=\s*(-\s*(?:0x[0-9A-Fa-f]+|\d+)|~\s*(?:0x[0-9A-Fa-f]+|\d+)|0x[0-9A-Fa-f]{5,8}|\d{6,10})[uUlL]*\s*;[ \t]*\n",
    );
    let call = re(r"\w\s*\(\s*[^*(]");
    let mut out = vec![];
    for found in finditer(&site, clean, lo, hi) {
        let lhs = strip(group(clean, &found, 2));
        if !wide(group(clean, &found, 3))? {
            continue;
        }
        let has = |p: &str| lhs.windows(2).any(|w| w[0] == p.chars().next().unwrap() && w[1] == p.chars().nth(1).unwrap());
        let mut plain: Text = vec![];
        let mut i = 0;
        while i < lhs.len() {
            if lhs[i..].starts_with(&['(', '*', '(']) {
                i += 3;
            } else {
                plain.push(lhs[i]);
                i += 1;
            }
        }
        if has("++") || has("--") || call.search(&plain, 0).is_some() {
            continue;
        }
        if ["if", "while", "for", "return", "else"].iter().any(|p| lhs.starts_with(&p.chars().collect::<Vec<_>>()[..])) {
            continue;
        }
        out.push(found);
    }
    Some(out)
}

fn apply(source: &[char], sites: &[&Vec<Option<usize>>]) -> Text {
    let mut out = source.to_vec();
    let mut ordered: Vec<&&Vec<Option<usize>>> = sites.iter().collect();
    ordered.sort_by_key(|m| std::cmp::Reverse(m[0].unwrap()));
    for found in ordered {
        let (l0, l1) = span(found, 2);
        let lhs: String = strip(&source[l0..l1]).iter().collect();
        let (k0, k1) = span(found, 3);
        let k: String = no_space(&source[k0..k1]).iter().collect();
        let ind: String = source[span(found, 1).0..span(found, 1).1].iter().collect();
        let line: Text = format!("{ind}{{ s32 {LOCAL} = {k}; {LOCAL} &= {lhs}; {lhs} = {LOCAL}; }}\n").chars().collect();
        let (s0, s1) = span(found, 0);
        let mut next = out[..s0].to_vec();
        next.extend(line);
        next.extend_from_slice(&out[s1..]);
        out = next;
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut all = sites(source, name)?;
    all.truncate(LIMIT);
    let mut picks: Vec<Vec<&Vec<Option<usize>>>> = all.iter().map(|s| vec![s]).collect();
    if all.len() > 1 {
        picks.push(all.iter().collect());
    }
    Some(picks.iter().map(|p| (FAMILY.to_string(), apply(source, p))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_local_twice_set.variants" => {
            let header = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
