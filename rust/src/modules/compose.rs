//! compose.py: independent children of one source merged into one (`edits`, `merge`, `rank`, `compositions`).
//! Items of `rank` and `compositions` are carried as `Item { rows, score, family, child }`; every function is ported
//! in full (scores are integers here: the callers' judge scores).
use super::difflib::Matcher;
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};
use std::collections::HashSet;

const TOP: usize = 8;
const PER_FAMILY: usize = 2;
const LIMIT: usize = 120;

type Tok = Vec<char>;
type Edit = (usize, usize, Vec<Tok>);

fn token_rx() -> Regex {
    rx(&[&cs(r"[A-Za-z_]\w*|0[xX][0-9a-fA-F]+|\d+|\s+|.")], DOTALL)
}

pub fn tokens(rg: &Regex, t: &[char]) -> Vec<Tok> {
    rg.find_all(t).iter().map(|c| t[c[0].unwrap()..c[1].unwrap()].to_vec()).collect()
}

pub fn edits(rg: &Regex, base: &[char], child: &[char]) -> (Vec<Tok>, Vec<Edit>) {
    let left = tokens(rg, base);
    let right = tokens(rg, child);
    let ops = Matcher::new(&left, &right).opcodes();
    let found = ops.iter().filter(|o| o.0 != "equal").map(|&(_, a, b, c, d)| (a, b, right[c..d].to_vec())).collect();
    (left, found)
}

fn apply(toks: &[Tok], mut found: Vec<Edit>) -> Option<Vec<char>> {
    found.sort_by_key(|e| (e.0, e.1));
    for w in found.windows(2) {
        let ((a1, b1, _), (a2, b2, _)) = (&w[0], &w[1]);
        if a2 < b1 || (a1 == a2 && (a1 == b1 || a2 == b2)) { return None; }
    }
    let mut out: Vec<char> = vec![];
    let mut at = 0;
    for (a, b, rep) in &found {
        for t in &toks[at..*a] { out.extend(t); }
        for t in rep { out.extend(t); }
        at = *b;
    }
    for t in &toks[at..] { out.extend(t); }
    Some(out)
}

pub fn merge(base: &[char], children: &[Vec<char>]) -> Option<Vec<char>> {
    let rg = token_rx();
    let toks = tokens(&rg, base);
    let mut found = vec![];
    for ch in children {
        let (_, own) = edits(&rg, base, ch);
        if own.is_empty() { return None; }
        found.extend(own);
    }
    apply(&toks, found)
}

#[derive(Clone)]
pub struct Item {
    pub rows: Option<i128>,
    pub score: Option<i128>,
    pub family: Vec<char>,
    pub child: Vec<char>,
}

pub fn rank(items: &[Item], top: i128, per_family: i128) -> Vec<Item> {
    let mut usable: Vec<&Item> = items.iter().filter(|i| i.score.is_some()).collect();
    usable.sort_by_key(|i| (i.rows.is_none(), i.rows.unwrap_or(0), i.score.unwrap()));
    let mut out = vec![];
    let mut per: Vec<(Vec<char>, i128)> = vec![];
    for it in usable {
        let n = per.iter().find(|p| p.0 == it.family).map_or(0, |p| p.1);
        if n >= per_family { continue; }
        match per.iter_mut().find(|p| p.0 == it.family) { Some(p) => p.1 += 1, None => per.push((it.family.clone(), 1)) }
        out.push(it.clone());
        if out.len() as i128 >= top { break; }
    }
    out
}

pub fn compositions(base: &[char], kids: &[(Vec<char>, Vec<char>)], limit: i128, triples: bool) -> Vec<(Vec<char>, Vec<char>)> {
    let rg = token_rx();
    let toks = tokens(&rg, base);
    let own: Vec<Option<Vec<Edit>>> = kids.iter().map(|(_, c)| { let f = edits(&rg, base, c).1; if f.is_empty() { None } else { Some(f) } }).collect();
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    seen.insert(base.to_vec());
    let mut merged: HashSet<(usize, usize)> = HashSet::new();
    let n = kids.len();
    let mut pairs: Vec<(usize, usize)> = vec![];
    for i in 0..n { for j in i + 1..n { pairs.push((i, j)); } }
    pairs.sort_by_key(|p| (p.0 + p.1, *p));
    for (i, j) in pairs {
        if kids[i].0 == kids[j].0 { continue; }
        let (Some(a), Some(b)) = (&own[i], &own[j]) else { continue };
        let mut all = a.clone();
        all.extend(b.iter().cloned());
        let Some(text) = apply(&toks, all) else { continue };
        merged.insert((i, j));
        if !seen.contains(&text) {
            seen.insert(text.clone());
            let mut name = kids[i].0.clone();
            name.push('+');
            name.extend(&kids[j].0);
            out.push((name, text));
            if out.len() as i128 >= limit { return out; }
        }
    }
    if !triples { return out; }
    let mut groups: Vec<(usize, usize, usize)> = vec![];
    for i in 0..n { for j in i + 1..n { for k in j + 1..n { groups.push((i, j, k)); } } }
    groups.sort_by_key(|g| (g.0 + g.1 + g.2, *g));
    for (i, j, k) in groups {
        if !(merged.contains(&(i, j)) && merged.contains(&(i, k)) && merged.contains(&(j, k))) { continue; }
        let mut all = vec![];
        for x in [i, j, k] { all.extend(own[x].as_ref().unwrap().iter().cloned()); }
        let Some(text) = apply(&toks, all) else { continue };
        if seen.contains(&text) { continue; }
        seen.insert(text.clone());
        let mut name = kids[i].0.clone();
        for x in [j, k] { name.push('+'); name.extend(&kids[x].0); }
        out.push((name, text));
        if out.len() as i128 >= limit { break; }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let optint = |x: &str| if x == "none" { None } else { Some(x.parse::<i128>().unwrap()) };
    match name {
        "compose.edits" => {
            let rg = token_rx();
            let (left, found) = edits(&rg, &text(a[0]), &text(a[1]));
            Some(tuple(&[
                list(&left, |t| s(t)),
                list(&found, |(x, y, r)| tuple(&[x.to_string(), y.to_string(), list(r, |t| s(t))])),
            ]))
        }
        "compose.merge" => {
            let kids: Vec<Vec<char>> = items(a[1]).iter().map(|x| text(x)).collect();
            Some(opt(merge(&text(a[0]), &kids), |t| s(&t)))
        }
        "compose.rank" => {
            let its: Vec<Item> = items(a[0]).iter().map(|x| {
                let f = items(x);
                Item { rows: optint(f[0]), score: optint(f[1]), family: text(f[2]), child: text(f[3]) }
            }).collect();
            let r = rank(&its, a[1].parse().unwrap(), a[2].parse().unwrap());
            Some(list(&r, |i| format!("[{},{},{},{}]", opt(i.rows, |v| v.to_string()), opt(i.score, |v| v.to_string()), s(&i.family), s(&i.child))))
        }
        "compose.compositions" => {
            let kids: Vec<(Vec<char>, Vec<char>)> = items(a[1]).iter().map(|x| {
                let f = items(x);
                (text(f[f.len() - 2]), text(f[f.len() - 1]))
            }).collect();
            let r = compositions(&text(a[0]), &kids, a[2].parse().unwrap(), boolean(a[3]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
