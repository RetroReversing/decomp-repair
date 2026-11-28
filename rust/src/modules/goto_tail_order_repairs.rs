//! goto_tail_order_repairs.py: arms that end in the same two statements and the same `goto`, written in two orders.
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::{cs, escape};
use crate::pyre::{Regex, MULTILINE};
use std::collections::HashSet;

const IDENT: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 8;

#[derive(Clone)]
struct Stmt {
    start: usize,
    end: usize,
    lhs: (usize, usize),
    rhs: (usize, usize),
}

fn statement() -> Regex {
    re(r"(?P<indent>[ \t]*)(?P<lhs>[^;{}=]+?)\s*=(?!=)\s*(?P<rhs>[^;{}]*);[ \t]*\n\Z", 0)
}

/// `_tail(clean, goto_start)`: the two assignments written right before the `goto`, in source order.
fn tail(clean: &[char], goto_start: usize, stmt: &Regex) -> Option<[Stmt; 2]> {
    let mut found: Vec<Stmt> = vec![];
    let mut at = goto_start;
    for _ in 0..2 {
        let end = at;
        let line_start = if end > 0 { (rfind_ch(clean, '\n', 0, end - 1) + 1) as usize } else { 0 };
        let t = &clean[..end];
        let m = stmt.match_at(t, line_start)?;
        found.push(Stmt { start: line_start, end, lhs: span(&m, 2), rhs: span(&m, 3) });
        at = line_start;
    }
    let b = found.pop().unwrap();
    let a = found.pop().unwrap();
    Some([b, a])
}

fn independent(clean: &[char], first: &Stmt, second: &Stmt) -> bool {
    let plain = re(&format!(r"\s*{IDENT}\s*\Z"), 0);
    let call = re(&format!(r"{IDENT}\s*\("), 0);
    for (one, two) in [(first, second), (second, first)] {
        let rhs = sl(clean, one.rhs.0, one.rhs.1);
        if rhs.contains(&'(') && call.search(rhs, 0).is_some() { return false; }
        let lhs = sl(clean, one.lhs.0, one.lhs.1);
        if plain.match_at(lhs, 0).is_none() { return false; }
        let pat = format!(r"(?<![\w.>]){}\b", escape(strip(lhs)).iter().collect::<String>());
        if re(&pat, 0).search(sl(clean, two.rhs.0, two.rhs.1), 0).is_some() { return false; }
    }
    strip(sl(clean, first.lhs.0, first.lhs.1)) != strip(sl(clean, second.lhs.0, second.lhs.1))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let sp = match find(source, name) { Some(s) => s, None => return vec![] };
    let text = sl(source, sp.0, sp.1);
    let clean = blank(text);
    let stmt = statement();
    let goto_re = re(&format!(r"(?m)^[ \t]*goto\s+(?P<label>{IDENT})\s*;"), MULTILINE);
    let mut groups: Vec<((Text, Text, Text), Vec<[Stmt; 2]>)> = vec![];
    for goto in goto_re.find_all(&clean) {
        let pair = match tail(&clean, goto[0].unwrap(), &stmt) { Some(p) => p, None => continue };
        if !independent(&clean, &pair[0], &pair[1]) { continue; }
        let key = (g(&clean, &goto, 1).to_vec(), strip(sl(&clean, pair[0].start, pair[0].end)).to_vec(), strip(sl(&clean, pair[1].start, pair[1].end)).to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, v)) => v.push(pair),
            None => groups.push((key, vec![pair])),
        }
    }
    let swapped = |chosen: &[&[Stmt; 2]]| -> Text {
        let mut c: Vec<&[Stmt; 2]> = chosen.to_vec();
        c.sort_by_key(|p| p[0].start);
        let mut out: Text = vec![];
        let mut last = 0usize;
        for p in c {
            out.extend_from_slice(sl(text, last, p[0].start));
            out.extend_from_slice(sl(text, p[1].start, p[1].end));
            out.extend_from_slice(sl(text, p[0].start, p[0].end));
            last = p[1].end;
        }
        out.extend_from_slice(from(text, last));
        cat(&[sl(source, 0, sp.0), &out, from(source, sp.1)])
    };
    let mut result: Vec<(Text, Text)> = vec![];
    let family = cs("goto_tail_order");
    for (_, pairs) in &groups {
        if pairs.len() < 2 { continue; }
        let rest: Vec<&[Stmt; 2]> = pairs[1..].iter().collect();
        result.push((family.clone(), swapped(&rest)));
        for (i, pair) in pairs.iter().take(6).enumerate() {
            if pairs.len() > 2 || i != 1 {
                result.push((family.clone(), swapped(&[pair])));
            }
        }
        if result.len() >= LIMIT { break; }
    }
    let mut seen: HashSet<Text> = HashSet::new();
    let mut unique = vec![];
    for (f, fixed) in result {
        if fixed != source && seen.insert(fixed.clone()) { unique.push((f, fixed)); }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_tail_order_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
