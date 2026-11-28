//! call_pair_order_peers.py: two calls of one function, written in the other order in one arm than in its peers.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re_m, span, Edit};
use super::cs;

const FAMILY: &str = "call_pair_order_peers";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let pair = re_m(&format!(
        r"^(?P<i1>[ \t]*)(?P<x>{ID})\s*=\s*(?P<f>{ID})\s*\(\s*(?P<p>{ID})\s*\)\s*;[ \t]*\n(?P<i2>[ \t]*)(?P<y>{ID})\s*=\s*(?P=f)\s*\(\s*(?P<q>{ID})\s*\)\s*;[ \t]*\n"
    ));
    let n = &pair.names;
    let c = &part.clean;
    // group key (callee, the unordered argument pair) -> hits, in insertion order
    let mut groups: Vec<((Vec<char>, Vec<Vec<char>>), Vec<Vec<Option<usize>>>)> = vec![];
    for hit in finditer(&pair, c, part.opening + 1, part.end) {
        let (p, q) = (group(c, &hit, n["p"]), group(c, &hit, n["q"]));
        if p == q || group(c, &hit, n["x"]) == group(c, &hit, n["y"]) {
            continue;
        }
        let mut args = vec![p.to_vec(), q.to_vec()];
        args.sort();
        let key = (group(c, &hit, n["f"]).to_vec(), args);
        match groups.iter_mut().find(|g| g.0 == key) {
            Some(g) => g.1.push(hit),
            None => groups.push((key, vec![hit])),
        }
    }
    let mut swaps: Vec<Vec<Option<usize>>> = vec![];
    for (_, hits) in &groups {
        if hits.len() < 3 {
            continue;
        }
        let mut orders: Vec<((Vec<char>, Vec<char>), Vec<&Vec<Option<usize>>>)> = vec![];
        for h in hits {
            let key = (group(c, h, n["p"]).to_vec(), group(c, h, n["q"]).to_vec());
            match orders.iter_mut().find(|o| o.0 == key) {
                Some(o) => o.1.push(h),
                None => orders.push((key, vec![h])),
            }
        }
        if orders.len() != 2 {
            continue;
        }
        orders.sort_by_key(|o| o.1.len());
        if orders[0].1.len() == orders[1].1.len() {
            continue;
        }
        swaps.extend(orders[0].1.iter().map(|h| (*h).clone()));
    }
    if swaps.is_empty() {
        return vec![];
    }
    let turn = |h: &Vec<Option<usize>>| -> Edit {
        let (start, end) = span(h, 0);
        let i2 = span(h, n["i2"]).0;
        let mut text = source[i2..end].to_vec();
        text.extend_from_slice(&source[start..i2]);
        (start, end, text)
    };
    let mut out: Vec<Vec<char>> = vec![];
    let mut push = |t: Vec<char>| if !out.contains(&t) { out.push(t) };
    for h in &swaps {
        push(edit(source, &[turn(h)]));
    }
    if swaps.len() > 1 {
        push(edit(source, &swaps.iter().map(turn).collect::<Vec<_>>()));
    }
    out.into_iter().filter(|t| t != source).take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_pair_order_peers.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
