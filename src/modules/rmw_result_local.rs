//! rmw_result_local.py: the mask of a word update held in the local the neighbouring arms keep their result in.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "rmw_result_local";
const LIMIT: usize = 16;
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";

fn grp(t: &[char], c: &[Option<usize>], n: usize) -> Vec<char> {
    match (c[2 * n], c[2 * n + 1]) { (Some(a), Some(b)) => t[a..b].to_vec(), _ => vec![] }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let span = match find(source, name) { Some(s) => s, None => return vec![] };
    let clean = blank(source);
    let opening = match clean[span.0..span.1].iter().position(|c| *c == '{') { Some(p) => span.0 + p, None => return vec![] };
    let closing = match clean[..span.1].iter().rposition(|c| *c == '}') { Some(p) => p, None => return vec![] };
    if closing < opening || rx(&[&cs(r"^\s*#")], MULTILINE).search(&clean[span.0..span.1], 0).is_some() { return vec![]; }
    let body = &clean[opening..closing];
    let head = &clean[opening + 1..closing];
    let loc_rx = rx(&[&cs(&format!(r"^[ \t]*((?:unsigned\s+|signed\s+)*(?:u8|s8|u16|s16|u32|s32|int|long|short|unsigned))\s+({ID})\s*;"))], MULTILINE);
    let mut declared: Vec<Vec<char>> = vec![];
    for m in loc_rx.find_all(head) {
        let n = grp(head, &m, 2);
        if !declared.contains(&n) { declared.push(n); }
    }
    let mut shared: Vec<(usize, Vec<char>)> = vec![];
    for local in &declared {
        let c = rx(&[&cs(r"^\s*"), local, &cs(r"\s*=(?!=)")], MULTILINE).find_all(body).len();
        if c >= 3 { shared.push((c, local.clone())); }
    }
    shared.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let store = rx(&[&cs(&format!(
        r"^([ \t]*)(?P<lv>\*\(.+?\))\s*=\s*(?P<cast>\(\s*(?:u32|s32|unsigned int|unsigned|int)\s*\)\s*)?\(\s*\(\s*(?P<x>{ID})\s*&\s*(?P<mask>{NUM})\s*\)\s*\|\s*(?P<rest>.+)\)\s*;[ \t]*$"))], MULTILINE);
    let hay = &clean[..closing];
    let mut out = vec![];
    let mut pos = opening;
    while let Some(m) = store.search(hay, pos) {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        pos = if me > ms { me } else { me + 1 };
        let indent = grp(hay, &m, 1);
        let lv = grp(hay, &m, 2);
        let word = grp(hay, &m, 4);
        let mask = grp(hay, &m, 5);
        let rest = strip(&grp(hay, &m, 6)).to_vec();
        let lo = opening.max(ms.saturating_sub(600));
        let lo = if ms < 600 { opening.max(0) } else { lo };
        let lookback = &clean[lo..ms];
        let load = rx(&[&cs(r"^[ \t]*"), &word, &cs(r"\s*=\s*(?:\([^)]*\)\s*)?\(?\s*\*[^;\n]*;[ \t]*\n")], MULTILINE).find_all(lookback);
        if let Some(l) = load.last() {
            let loaded = lo + l[0].unwrap();
            for (_, var) in &shared {
                let vb = rx(&[&cs(r"\b"), var, &cs(r"\b")], 0);
                let va = rx(&[&cs(r"^\s*"), var, &cs(r"\s*=")], MULTILINE);
                if vb.search(&clean[ms..me], 0).is_some() || va.search(&clean[loaded..ms], 0).is_some() { continue; }
                let mut chain: Vec<char> = vec![];
                let mut push = |p: &[&[char]]| for x in p { chain.extend_from_slice(x) };
                let (nl, eq, sp, amp, bar, lp, rp, sc) = (cs("\n"), cs(" = "), cs(" "), cs(" & "), cs(" | ("), cs("("), cs(")"), cs(";"));
                let _ = (&sp, &lp);
                push(&[&indent, var, &eq, &word, &amp, var, &sc, &nl, &indent, var, &eq, var, &bar, &rest, &rp, &sc, &nl, &indent, strip(&lv), &eq, var, &sc]);
                let mut new: Vec<char> = source[..loaded].to_vec();
                new.extend_from_slice(&indent);
                new.extend_from_slice(var);
                new.extend(cs(" = "));
                new.extend_from_slice(&mask);
                new.extend(cs(";\n"));
                new.extend_from_slice(&source[loaded..ms]);
                new.extend(chain);
                new.extend_from_slice(&source[me..]);
                if new != source {
                    out.push((FAMILY.to_string(), new));
                    break;
                }
            }
        }
        if pos > hay.len() { break; }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_result_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
