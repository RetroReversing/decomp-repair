//! halved_halfword_one_word.py: a signed halfword halved from the one shifted word its sign and its value both come from.
use super::csource::strip;
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, Edit};
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "halved_halfword_one_word";
const LIMIT: usize = 6;
const SIGN: &str = r"(?:0[xX]1[fF]|31)";
const SIXTEEN: &str = r"(?:0[xX]10|16)";
const U32: &str = r"\(\s*(?:u32|unsigned(?:\s+int)?)\s*\)";

type Text = Vec<char>;

fn bit(x: &str) -> String {
    format!(r"{U32}\s*\(\s*(?P<{x}>{IDENT})\s*<<\s*{SIXTEEN}\s*\)\s*>>\s*{SIGN}")
}

fn halve(bias1: &str, bias2: &str) -> String {
    format!(
        r"(?P<d>{IDENT})\s*=\s*\(\s*(?:u16|unsigned\s+short)\s*\)\s*\(\s*\(\s*s32\s*\)\s*\(\s*(?:\(\s*s16\s*\)\s*(?P<h1>{IDENT})\s*\+\s*{bias1}|{bias2}\s*\+\s*\(\s*s16\s*\)\s*(?P<h2>{IDENT}))\s*\)\s*>>\s*1\s*\)\s*;"
    )
}

fn block(x: &[char], dest: &[char]) -> Text {
    let (x, d): (String, String) = (x.iter().collect(), dest.iter().collect());
    format!("{{ u32 w = (u32) ({x} << 0x10); s32 h = (s32) w >> 16; h += w >> 31; {d} = (u16) (h >> 1); }}").chars().collect()
}

struct Names(Vec<(Text, Decl)>);

impl Names {
    fn get(&self, n: &[char]) -> Option<&Decl> {
        self.0.iter().rev().find(|(k, _)| k == n).map(|(_, d)| d)
    }
}

fn names_of(part: &View) -> Names {
    Names(locals_for(part).into_iter().map(|d| (d.name(part).to_vec(), d)).collect())
}

/// `_sites(part)`: `(start, end, dest, x)` of each halving, the split form first and then the inline one.
fn sites(part: &View) -> Vec<(usize, usize, Text, Text)> {
    let clean = &part.clean;
    let names = names_of(part);
    let (lo, hi) = (part.opening + 1, part.end - 1);
    let mut found = vec![];
    let split: Regex = re(&format!(r"(?P<t>{IDENT})\s*=\s*{}\s*;\s*{}", bit("x"), halve(&format!(r"(?P<t1>{IDENT})"), &format!(r"(?P<t2>{IDENT})"))));
    let n = &split.names;
    for hit in finditer(&split, clean, lo, hi) {
        let g = |k: &str| if hit[2 * n[k]].is_some() { Some(group(clean, &hit, n[k]).to_vec()) } else { None };
        let (x, t, d) = (g("x").unwrap(), g("t").unwrap(), g("d").unwrap());
        if g("h1").or(g("h2")) != Some(x.clone()) || g("t1").or(g("t2")) != Some(t.clone()) {
            continue;
        }
        let Some(decl) = names.get(&t) else { continue };
        if refs(part, decl).len() != 2 || d == x || d == t {
            continue;
        }
        found.push((hit[0].unwrap(), hit[1].unwrap(), d, x));
    }
    let inline: Regex = re(&halve(&format!(r"\(\s*{}\s*\)", bit("b1")), &format!(r"\(\s*{}\s*\)", bit("b2"))));
    let n = &inline.names;
    for hit in finditer(&inline, clean, lo, hi) {
        let g = |k: &str| if hit[2 * n[k]].is_some() { Some(group(clean, &hit, n[k]).to_vec()) } else { None };
        let x = g("b1").or(g("b2")).unwrap();
        if g("h1").or(g("h2")) != Some(x.clone()) || g("d").unwrap() == x {
            continue;
        }
        found.push((hit[0].unwrap(), hit[1].unwrap(), g("d").unwrap(), x));
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if strip(part.body()).is_empty() {
        return vec![];
    }
    let names = names_of(&part);
    let copy_re = re(&format!(r"\s*(?P<v>{IDENT})\s*=\s*(?P<d>{IDENT})\s*;"));
    let (gv, gd) = (copy_re.names["v"], copy_re.names["d"]);
    let (mut plain, mut folded): (Vec<Edit>, Vec<Edit>) = (vec![], vec![]);
    for (start, end, dest, x) in sites(&part).into_iter().take(LIMIT) {
        plain.push((start, end, block(&x, &dest)));
        let hi = part.end - 1;
        let region = slice(&part.clean, 0, hi);
        let mut fold: Option<Edit> = None;
        if end <= region.len() {
            if let Some(copy) = copy_re.match_at(region, end) {
                let (cv, cd) = (group(region, &copy, gv), group(region, &copy, gd));
                if cd == &dest[..] && names.get(&dest).map_or(false, |d| refs(&part, d).len() == 2) && cv != &x[..] {
                    fold = Some((start, copy[1].unwrap(), block(&x, cv)));
                }
            }
        }
        folded.push(fold.unwrap_or((start, end, block(&x, &dest))));
    }
    if plain.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = plain.iter().map(|one| edit(source, &[one.clone()])).collect();
    for (one, base) in folded.iter().zip(&plain) {
        if one != base {
            out.push(edit(source, &[one.clone()]));
        }
    }
    if plain.len() > 1 {
        out.push(edit(source, &plain));
        if folded != plain {
            out.push(edit(source, &folded));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halved_halfword_one_word.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
