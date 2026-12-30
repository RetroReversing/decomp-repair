//! global_site_forms.py: each use of a global written as the target uses it.
//! `None` (keep the Python): an assembly constant `int(x, 0)` rejects (decimal with leading zeros) or beyond 128 bits.
use super::{cs, escape, rx};
use crate::modules::csource;
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const LIMIT: usize = 96;
const SITES: usize = 8;
const INT: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn re(p: &str, f: u32) -> Regex { rx(&[&cs(p)], f) }
fn join(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn g<'a>(t: &'a [char], c: &Caps, n: usize) -> &'a [char] { csource::grp(t, c, n).unwrap() }
fn gs(t: &[char], c: &Caps, n: usize) -> String { g(t, c, n).iter().collect() }
fn esc(s: &[char]) -> String { escape(s).iter().collect() }

fn load_rx() -> Regex { re(r"^(lb|lbu|lh|lhu|lw)\s+(\$\w+)\s*,\s*%lo\(\s*([A-Za-z_]\w*)\s*\)\s*\(", 0) }
fn branch_rx() -> Regex { re(r"^(beqz|bnez|beqzl|bnezl)\s+(\$\w+)\s*,", 0) }

/// Python `int(text, 0)` for `[-]0x..` or `[-]digits`.
fn int0(t: &[char]) -> Option<i128> {
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') { Some(b) => (true, b), None => (false, s.as_str()) };
    let v = if let Some(h) = body.strip_prefix("0x").or_else(|| body.strip_prefix("0X")) {
        i128::from_str_radix(h, 16).ok()?
    } else {
        if body.len() > 1 && body.starts_with('0') && body.chars().any(|c| c != '0') { return None; }
        body.parse::<i128>().ok()?
    };
    Some(if neg { -v } else { v })
}

fn lines(asm: &[char]) -> Vec<Text> {
    let comment = re(r"/\*.*?\*/", 0);
    let mut out = vec![];
    for line in csource::splitlines(asm) {
        let text = csource::strip(&csource::sub(&comment, line, &[])).to_vec();
        let t: String = text.iter().collect();
        if !text.is_empty() && !(t.starts_with('.') || t.starts_with("glabel") || t.starts_with("endlabel") || t.starts_with('#'))
            && !t.ends_with(':') && t != "nop" {
            out.push(text);
        }
    }
    out
}

#[derive(Clone, PartialEq)]
enum Fact { Sum(Text, i128), Test(Text, bool, i128) } // Test: (symbol, is_zero, bound)

type FactMap = Vec<(Text, Vec<Fact>)>;

fn put(map: &mut FactMap, op: &[char], fact: Fact) {
    let i = match map.iter().position(|(k, _)| k == op) { Some(i) => i, None => { map.push((op.to_vec(), vec![])); map.len() - 1 } };
    if !map[i].1.contains(&fact) { map[i].1.push(fact); }
}

fn facts(asm: &[char]) -> Option<(FactMap, FactMap)> {
    let (mut sums, mut tests): (FactMap, FactMap) = (vec![], vec![]);
    let ls = lines(asm);
    let (load_r, branch_r) = (load_rx(), branch_rx());
    for (index, line) in ls.iter().enumerate() {
        let Some(load) = load_r.match_at(line, 0) else { continue };
        let (op, register, symbol) = (g(line, &load, 1), g(line, &load, 2), g(line, &load, 3));
        let after = &ls[(index + 1).min(ls.len())..(index + 3).min(ls.len())];
        if after.is_empty() { continue; }
        let first = &after[0];
        let reg = esc(register);
        let added = re(&format!(r"addiu\s+{reg}\s*,\s*{reg}\s*,\s*(-?{INT})$"), 0).match_at(first, 0);
        let less = re(&format!(r"sltiu?\s+(\$\w+)\s*,\s*{reg}\s*,\s*(-?{INT})$"), 0).match_at(first, 0);
        let branch = branch_r.match_at(first, 0);
        if let Some(a) = added {
            put(&mut sums, op, Fact::Sum(symbol.to_vec(), int0(g(first, &a, 1))?));
        } else if let Some(l) = less {
            let follow = if after.len() > 1 { branch_r.match_at(&after[1], 0) } else { None };
            if let Some(f) = follow {
                if g(&after[1], &f, 2) == g(first, &l, 1) {
                    put(&mut tests, op, Fact::Test(symbol.to_vec(), false, int0(g(first, &l, 2))?));
                }
            }
        } else if branch.as_ref().is_some_and(|b| g(first, b, 2) == register) {
            put(&mut tests, op, Fact::Test(symbol.to_vec(), true, 0));
        } else if re(&format!(r"mtc1\s+{reg}\s*,"), 0).match_at(first, 0).is_some() {
            put(&mut sums, op, Fact::Sum(symbol.to_vec(), 0));
        }
    }
    Some((sums, tests))
}

fn loads(asm: &[char]) -> Vec<(Text, Text)> {
    let load_r = load_rx();
    let mut out: Vec<(Text, Text)> = vec![];
    for line in lines(asm) {
        if let Some(m) = load_r.match_at(&line, 0) {
            let (op, sym) = (g(&line, &m, 1).to_vec(), g(&line, &m, 3).to_vec());
            match out.iter_mut().find(|(k, _)| *k == sym) { Some(e) => e.1 = op, None => out.push((sym, op)) }
        }
    }
    out
}

/// (begin, finish, symbol, kind (0 sum, 1 test), polarity)
type Site = (usize, usize, Text, u8, bool);

fn sites(clean: &[char], start: usize, end: usize, symbols: &[(Text, Text)]) -> Vec<Site> {
    let mut order: Vec<&Text> = symbols.iter().map(|(k, _)| k).collect();
    order.sort_by(|a, b| b.len().cmp(&a.len()));
    let names = order.iter().map(|s| esc(s)).collect::<Vec<_>>().join("|");
    if names.is_empty() { return vec![]; }
    let patterns: [(u8, String); 4] = [
        (0, format!(r"\(\s*({names})\s*[+-]\s*{INT}\s*\)(?=\s*\*)")),
        (0, format!(r"(?<![\w.\]>])\b({names})\b(?=\s*\*\s*[\d.])")),
        (1, format!(r"\b({names})\b\s*(!=|==)\s*0\b(?![xX.])")),
        (1, format!(r"\b({names})\b\s*(<|>=)\s*{INT}\b")),
    ];
    let limited = &clean[..end.min(clean.len())];
    let mut found: Vec<Site> = vec![];
    let mut taken: Vec<(usize, usize)> = vec![];
    for (kind, pattern) in &patterns {
        let r = re(pattern, 0);
        let mut pos = start;
        while let Some(hit) = r.search(limited, pos) {
            let (a0, b0) = (hit[0].unwrap(), hit[1].unwrap());
            pos = if b0 == a0 { b0 + 1 } else { b0 };
            if b0 == a0 { /* patterns never match empty */ }
            if taken.iter().any(|&(a, b)| a0 < b && a < b0) { continue; }
            taken.push((a0, b0));
            let polarity = if *kind == 1 { matches!(gs(limited, &hit, 2).as_str(), "!=" | "<") } else { true };
            found.push((a0, b0, g(limited, &hit, 1).to_vec(), *kind, polarity));
        }
    }
    found.sort();
    found
}

fn write(kind: u8, fact: &Fact, polarity: bool) -> String {
    match (kind, fact) {
        (0, Fact::Sum(symbol, added)) => {
            let sy: String = symbol.iter().collect();
            if *added == 0 { return sy; }
            format!("({sy} {} {})", if *added > 0 { "+" } else { "-" }, added.abs())
        }
        (_, Fact::Test(symbol, zero, bound)) => {
            let sy: String = symbol.iter().collect();
            if *zero { format!("{sy} {} 0", if polarity { "!=" } else { "==" }) } else { format!("{sy} {} {bound}", if polarity { "<" } else { ">=" }) }
        }
        _ => unreachable!(),
    }
}

fn declare(source: &[char], wanted: &[char], like: &[char]) -> Text {
    let clean = csource::blank(source);
    if re(&format!(r"\bextern\b[^;\n]*\b{}\b", esc(wanted)), 0).search(&clean, 0).is_some() { return source.to_vec(); }
    let Some(line) = re(&format!(r"^[ \t]*extern[^;\n\[\]()]*\b{}\s*;[ \t]*\n", esc(like)), MULTILINE).search(&clean, 0) else { return source.to_vec() };
    let (a, b) = (line[0].unwrap(), line[1].unwrap());
    let renamed = csource::sub(&re(&format!(r"\b{}\b", esc(like)), 0), &source[a..b], wanted);
    join(&[&source[..b], &renamed, &source[b..]])
}

fn squash(t: &[char]) -> String {
    let mut words: Vec<String> = vec![];
    let mut cur = String::new();
    for &c in t {
        if py_isspace(c) { if !cur.is_empty() { words.push(std::mem::take(&mut cur)); } } else { cur.push(c); }
    }
    if !cur.is_empty() { words.push(cur); }
    words.join(" ")
}

/// `itertools.combinations(range(n), count)` in lexicographic order.
fn combinations(n: usize, count: usize) -> Vec<Vec<usize>> {
    fn go(start: usize, n: usize, left: usize, cur: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if left == 0 { out.push(cur.clone()); return; }
        for i in start..n {
            cur.push(i);
            go(i + 1, n, left - 1, cur, out);
            cur.pop();
        }
    }
    let mut out = vec![];
    go(0, n, count, &mut vec![], &mut out);
    out
}

/// `variants(source, name, asm='')`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let (sums, tests) = facts(asm)?;
    let lds = loads(asm);
    if sums.is_empty() && tests.is_empty() { return Some(vec![]); }
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    let clean = csource::blank(source);
    let ss = sites(&clean, span.0, span.1, &lds);
    if ss.is_empty() || ss.len() > SITES { return Some(vec![]); }
    let family = cs("global_site_forms");
    let mut choices: Vec<Vec<(String, Text)>> = vec![];
    for (begin, end, symbol, kind, polarity) in &ss {
        let op = &lds.iter().find(|(k, _)| k == symbol).unwrap().1;
        let map = if *kind == 0 { &sums } else { &tests };
        let empty = vec![];
        let fs = map.iter().find(|(k, _)| k == op).map_or(&empty, |(_, v)| v);
        let current = squash(&source[*begin..*end]);
        // where the listing tests this very global that way, the draft has the right one: only its constant is in doubt
        let named = |f: &Fact| match f { Fact::Sum(s, _) | Fact::Test(s, _, _) => s == symbol };
        let own = fs.iter().any(named);
        let mut options = vec![];
        for f in fs {
            if own && !named(f) { continue; }
            let text = write(*kind, f, *polarity);
            if text != current {
                let sym = match f { Fact::Sum(s, _) | Fact::Test(s, _, _) => s.clone() };
                options.push((text, sym));
            }
        }
        choices.push(options);
    }
    let mut out: Vec<Text> = vec![];
    let finish = |out: Vec<Text>| out.into_iter().map(|c| (family.clone(), c)).collect::<Vec<_>>();
    for count in 1..=ss.len() {
        for idx in combinations(ss.len(), count) {
            if idx.iter().any(|&i| choices[i].is_empty()) { continue; }
            let mut counter = vec![0usize; count];
            'product: loop {
                let mut child = source.to_vec();
                let mut order: Vec<usize> = (0..count).collect();
                order.sort_by(|a, b| idx[*b].cmp(&idx[*a]));
                for &k in &order {
                    let (text, _) = &choices[idx[k]][counter[k]];
                    let (b, e) = (ss[idx[k]].0, ss[idx[k]].1);
                    child = join(&[&child[..b], &cs(text), &child[e..]]);
                }
                for k in 0..count {
                    let (_, wanted) = &choices[idx[k]][counter[k]];
                    child = declare(&child, wanted, &ss[idx[k]].2);
                }
                if !out.contains(&child) && child != source { out.push(child); }
                if out.len() >= LIMIT { return Some(finish(out)); }
                // advance the product counter (last position fastest)
                let mut p = count;
                loop {
                    if p == 0 { break 'product; }
                    p -= 1;
                    counter[p] += 1;
                    if counter[p] < choices[idx[p]].len() { break; }
                    counter[p] = 0;
                }
            }
        }
    }
    Some(finish(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_site_forms.variants" => {
            let asm = if a.get(2).is_none_or(|x| *x == "none") { vec![] } else { text(a[2]) };
            let Some(r) = variants(&text(a[0]), &text(a[1]), &asm) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
