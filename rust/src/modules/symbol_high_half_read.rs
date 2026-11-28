//! symbol_high_half_read.py: a word global's high halfword read as the variable shifted (`G >> 16`).
use super::{cs, rx};
use std::collections::HashMap;

const FAMILY: &str = "symbol_high_half_read";
const LIMIT: usize = 8;

fn grp<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> Option<&'a [char]> {
    match (c[2 * n], c[2 * n + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => None,
    }
}

fn join(parts: &[&[char]]) -> Vec<char> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn word_globals(text: &[char]) -> HashMap<Vec<char>, Vec<char>> {
    let re = rx(&[&cs(r"(?m)^extern ((?:unsigned )?\w+) (\w+);")], 0);
    let words = ["u32", "s32", "int", "unsigned int", "long", "unsigned long"];
    let mut out = HashMap::new();
    for m in re.find_all(text) {
        let ty = grp(text, &m, 1).unwrap();
        if words.iter().any(|w| cs(w) == ty) {
            out.insert(grp(text, &m, 2).unwrap().to_vec(), ty.to_vec());
        }
    }
    out
}

/// `variants(source, name=None, header=None, arch=None)`: `(family, text)` pairs.
pub fn variants(source: &[char], header: Option<&[char]>, arch: Option<&[char]>) -> Vec<(Vec<char>, Vec<char>)> {
    if let Some(a) = arch {
        if a != cs("mips").as_slice() {
            return vec![];
        }
    }
    let both = join(&[header.unwrap_or(&[]), &cs("\n"), source]);
    let words = word_globals(&both);
    let read = rx(&[&cs(r"\*\(\((u16|s16) \*\) \((?:\(\(char \*\) \(&(\w+)\)\) \+ 0|&(\w+))\)\)")], 0);
    let mut sites: Vec<(usize, usize, Vec<char>)> = vec![];
    for m in read.find_all(source) {
        let sym = grp(source, &m, 2).or_else(|| grp(source, &m, 3)).unwrap_or(&[]);
        let Some(ty) = words.get(sym) else { continue };
        let shifted = if ty.first() == Some(&'u') {
            join(&[&cs("("), sym, &cs(" >> 16)")])
        } else {
            join(&[&cs("((u32) "), sym, &cs(" >> 16)")])
        };
        let new = if grp(source, &m, 1).unwrap() == cs("u16").as_slice() { shifted } else { join(&[&cs("((s16) "), &shifted, &cs(")")]) };
        sites.push((m[0].unwrap(), m[1].unwrap(), new));
    }
    if sites.is_empty() {
        return vec![];
    }
    let apply = |chosen: &[&(usize, usize, Vec<char>)]| -> Vec<char> {
        let mut text = source.to_vec();
        let mut c: Vec<_> = chosen.to_vec();
        c.sort_by(|x, y| y.cmp(x));
        for (a, b, new) in c {
            text = join(&[&text[..*a], new, &text[*b..]]);
        }
        text
    };
    let mut out: Vec<Vec<char>> = sites.iter().map(|s| apply(&[s])).collect();
    if sites.len() > 1 {
        out.push(apply(&sites.iter().collect::<Vec<_>>()));
    }
    out.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_high_half_read.variants" => {
            let header = if a[2] == "none" { None } else { Some(text(a[2])) };
            let arch = if a[3] == "none" { None } else { Some(text(a[3])) };
            let r = variants(&text(a[0]), header.as_deref(), arch.as_deref());
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
