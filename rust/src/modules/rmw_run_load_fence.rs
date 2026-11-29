//! rmw_run_load_fence.py: three field updates in a row, one value read early and the next read held behind a scope.
//! `variants(source, name, header)` answers `Err(())` (the Python raises: `int(x, 0)` of a decimal with a leading zero
//! or one past 128 bits) otherwise `(family, new_source)` pairs.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, rstrip};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "rmw_run_load_fence";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const TYPE: &str = r"(?:[su](?:8|16|32)|(?:unsigned\s+|signed\s+)?(?:char|short|int))";

fn size_of(kind: &str) -> Option<u128> {
    match kind {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" | "short" => Some(2),
        "u32" | "s32" | "int" => Some(4),
        _ => None,
    }
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn words(t: &[char]) -> Vec<&[char]> {
    t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect()
}
fn joined_words(t: &[char]) -> String {
    words(t).iter().map(|w| st(w)).collect::<Vec<_>>().join(" ")
}
fn full(p: &str, flags: u32, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], flags, t)
}
fn number(t: &[char]) -> R<u128> {
    let mut e = t.len();
    while e > 0 && "uUlL".contains(t[e - 1]) {
        e -= 1;
    }
    int0(&t[..e])?.ok_or(())
}
fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn bare(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && text.last() == Some(&')') {
        let mut depth = 0i64;
        let mut at = 0;
        for (i, &c) in text.iter().enumerate() {
            at = i;
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth == 0 {
                break;
            }
        }
        if at != text.len() - 1 {
            return text;
        }
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

/// (key, base, offset, type)
#[derive(Clone, PartialEq)]
struct Place {
    key: Text,
    base: Text,
    off: u128,
    kind: Text,
}

fn last_word_size(kind: &[char]) -> Option<u128> {
    size_of(&st(words(kind).last()?))
}

fn place(text: &[char], source: &[char], header: &[char]) -> R<Option<Place>> {
    let text = bare(text);
    let member = full(&format!(r"M2C_FIELD\(\s*({ID})\s*,\s*({TYPE})\s*\*\s*,\s*({NUM})\s*\)"), 0, &text);
    let deref = || {
        full(&format!(r"\*\s*\(\s*({TYPE})\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*\(?\s*({ID})\s*\)?\s*\+\s*({NUM})\s*\)"), 0, &text)
            .map(|m| (m, 1usize, 2usize))
    };
    let hit = member.map(|m| (m, 2usize, 1usize)).or_else(deref);
    if let Some((m, ti, bi)) = hit {
        let g = |k: usize| text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        let kind: Text = joined_words(&g(ti)).chars().collect();
        if last_word_size(&kind).is_none() {
            return Ok(None);
        }
        return Ok(Some(Place { key: squash(&text), base: g(bi), off: number(&g(3))?, kind }));
    }
    if full(ID, 0, &text).is_some() {
        let t = st(&text);
        let mut hay = header.to_vec();
        hay.push('\n');
        hay.extend_from_slice(source);
        let found = re(&format!(r"\bextern\s+({TYPE})\s+{t}\s*;")).search(&hay, 0);
        if let Some(f) = found {
            let kind = joined_words(&hay[f[2].unwrap()..f[3].unwrap()]);
            let mut base = vec!['&'];
            base.extend_from_slice(&text);
            return Ok(Some(Place { key: text.clone(), base, off: 0, kind: kind.chars().collect() }));
        }
    }
    Ok(None)
}

fn value(rhs: &[char]) -> Option<(Text, char, Text)> {
    let mut text = strip(rhs).to_vec();
    if let Some(c) = full(&format!(r"\(\s*{TYPE}\s*\)\s*\((.*)\)"), DOTALL, &text) {
        text = strip(&text[c[2].unwrap()..c[3].unwrap()]).to_vec();
    }
    let hit = full(&format!(r"(.+?)\s*([-+|&^])\s*(-?{NUM})"), DOTALL, &text)?;
    let g = |k: usize| text[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
    Some((strip(&g(1)).to_vec(), g(2)[0], g(3)))
}

#[derive(Clone)]
enum Item {
    Load(Text, Place),
    Update(Place, char, Text, Option<Text>),
}

fn statement(lhs: &[char], op: Option<char>, rhs: &[char], source: &[char], header: &[char], loads: &[(Text, Place)]) -> R<Option<Item>> {
    let (lhs, rhs) = (strip(lhs), strip(rhs));
    if op.is_none() && full(ID, 0, lhs).is_some() {
        if let Some(p) = place(rhs, source, header)? {
            if place(lhs, source, header)?.is_none() {
                return Ok(Some(Item::Load(lhs.to_vec(), p)));
            }
        }
    }
    let Some(pl) = place(lhs, source, header)? else { return Ok(None) };
    if let Some(o) = op {
        return Ok(if full(&format!(r"-?{NUM}"), 0, rhs).is_some() { Some(Item::Update(pl, o, rhs.to_vec(), None)) } else { None });
    }
    let Some((first, operator, constant)) = value(rhs) else { return Ok(None) };
    if let Some(l) = loads.iter().find(|l| l.0 == first) {
        return Ok(if l.1.key == pl.key { Some(Item::Update(pl, operator, constant, Some(first))) } else { None });
    }
    let other = place(&first, source, header)?;
    Ok(match other {
        Some(o) if o.key == pl.key => Some(Item::Update(pl, operator, constant, None)),
        _ => None,
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Open,
    Close,
    Statement,
}
type Token = (Kind, usize, usize);

fn runs(source: &[char], clean: &[char], start: usize, end: usize, header: &[char]) -> R<Vec<(Vec<Item>, Vec<Token>)>> {
    let (open, close_, stmt, blank_) = (re(r"(?:do\s*)?\{\s*"), re(r"\}(?:\s*while\s*\(\s*0\s*\)\s*;)?\s*"), re(r"([^;{}=]+?)\s*([-+|&^]?)=(?!=)\s*([^;{}]+);\s*"), re(r"\s*"));
    let stop = re(r"[;{}]");
    let mut out = vec![];
    let mut at = start;
    while at < end {
        let (mut tokens, mut items, mut loads): (Vec<Token>, Vec<Item>, Vec<(Text, Place)>) = (vec![], vec![], vec![]);
        while at < end {
            let gap = blank_.match_at(clean, at).unwrap()[1].unwrap();
            let (opening, closing) = (open.match_at(clean, gap), close_.match_at(clean, gap));
            if opening.is_some() || closing.is_some() {
                let kind = if opening.is_some() { Kind::Open } else { Kind::Close };
                let f = opening.or(closing).unwrap();
                tokens.push((kind, gap, f[1].unwrap()));
                at = f[1].unwrap();
                continue;
            }
            let Some(f) = stmt.match_at(clean, gap) else { break };
            let g = |k: usize| &clean[f[2 * k].unwrap()..f[2 * k + 1].unwrap()];
            let op = g(2).first().copied();
            let Some(item) = statement(g(1), op, g(3), source, header, &loads)? else { break };
            if let Item::Load(t, p) = &item {
                loads.retain(|l| l.0 != *t);
                loads.push((t.clone(), p.clone()));
            }
            items.push(item);
            tokens.push((Kind::Statement, gap, f[1].unwrap()));
            at = f[1].unwrap();
        }
        if !items.is_empty() {
            out.push((items, tokens));
        }
        at = match stop.search(clean, at) {
            Some(s) => s[1].unwrap(),
            None => end,
        };
    }
    Ok(out)
}

fn span(tokens: &[Token]) -> Option<(usize, usize)> {
    let marks: Vec<usize> = (0..tokens.len()).filter(|&i| tokens[i].0 == Kind::Statement).collect();
    let (mut first, mut last) = (marks[0], marks[marks.len() - 1]);
    loop {
        let (mut depth, mut low) = (0i64, 0i64);
        for t in &tokens[first..=last] {
            depth += (t.0 == Kind::Open) as i64 - (t.0 == Kind::Close) as i64;
            low = low.min(depth);
        }
        if low < 0 {
            first = (0..first).rev().find(|&i| tokens[i].0 == Kind::Open)?;
        } else if depth > 0 {
            last = (last + 1..tokens.len()).find(|&i| tokens[i].0 == Kind::Close)?;
        } else {
            return Some((tokens[first].1, tokens[last].2));
        }
    }
}

fn updates(items: &[Item], body: &[char]) -> Option<Vec<(Place, char, Text)>> {
    let ups: Vec<(&Place, char, &Text, &Option<Text>)> = items.iter().filter_map(|i| if let Item::Update(p, o, k, t) = i { Some((p, *o, k, t)) } else { None }).collect();
    let lds: Vec<(&Text, &Place)> = items.iter().filter_map(|i| if let Item::Load(t, p) = i { Some((t, p)) } else { None }).collect();
    if ups.len() != 3 {
        return None;
    }
    let mut a: Vec<&Text> = ups.iter().filter_map(|u| u.3.as_ref()).collect();
    let mut b: Vec<&Text> = lds.iter().map(|l| l.0).collect();
    a.sort();
    b.sort();
    if a != b {
        return None;
    }
    for (temp, _) in &lds {
        if re(&format!(r"\b{}\b", st(temp))).find_all(body).len() != 3 {
            return None;
        }
    }
    let places: Vec<&Place> = ups.iter().map(|u| u.0).collect();
    let mut bases: Vec<&Text> = places.iter().map(|p| &p.base).collect();
    bases.sort();
    bases.dedup();
    if bases.len() != 1 {
        let mut keys: Vec<&Text> = places.iter().map(|p| &p.key).collect();
        keys.sort();
        keys.dedup();
        if !places.iter().all(|p| p.base.first() == Some(&'&')) || keys.len() != 3 {
            return None;
        }
    } else {
        let mut ranges: Vec<(u128, u128)> = places.iter().map(|p| (p.off, p.off + last_word_size(&p.kind).unwrap())).collect();
        ranges.sort();
        if ranges.windows(2).any(|w| w[0].1 > w[1].0) {
            return None;
        }
    }
    Some(ups.iter().map(|u| (u.0.clone(), u.1, u.2.clone())).collect())
}

fn fresh(clean: &[char], base: &str) -> String {
    let mut name = base.to_string();
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name.push('_');
    }
    name
}

fn source_text(source: &[char], clean: &[char], start: usize, stop: usize, key: &[char]) -> Text {
    let pieces: Vec<String> = key.iter().map(|&c| st(&escape(&[c]))).collect();
    let pattern = rx(&[&cs(&pieces.join(r"\s*"))], 0);
    match pattern.search(&clean[..stop.min(clean.len())], start) {
        Some(f) => source[f[0].unwrap()..f[1].unwrap()].to_vec(),
        None => key.to_vec(),
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let body = sl(clean, part.opening, part.end);
    if re(r"\bvolatile\b|\basm\b").search(body, 0).is_some() {
        return Ok(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (items, tokens) in runs(source, clean, part.opening + 1, part.end - 1, header)? {
        let Some(ups) = updates(&items, body) else { continue };
        let Some((start, stop)) = span(&tokens) else { continue };
        let mut indent: Text = {
            let line = (0..start).rev().find(|&i| source[i] == '\n').map_or(0, |p| p + 1);
            source[line..start].to_vec()
        };
        if !strip(&indent).is_empty() {
            indent = cs("    ");
        }
        let (early, late) = (fresh(clean, "rmw_early"), fresh(clean, "rmw_late"));
        let perms = [[0, 1, 2], [0, 2, 1], [1, 0, 2], [1, 2, 0], [2, 0, 1], [2, 1, 0]];
        for p in perms {
            let (whole, first, second) = (&ups[p[0]], &ups[p[1]], &ups[p[2]]);
            let [x, y, z] = [whole, first, second].map(|u| st(&source_text(source, clean, start, stop, &u.0.key)));
            let lines = [
                format!("{early} = {y};"),
                format!("{x} {}= {};", whole.1, st(&whole.2)),
                "do {".to_string(),
                format!("    {late} = {z};"),
                format!("    {y} = ({}) ({early} {} {});", st(&first.0.kind), first.1, st(&first.2)),
                "} while (0);".to_string(),
                format!("{z} = ({}) ({late} {} {});", st(&second.0.kind), second.1, st(&second.2)),
            ];
            let sep: String = format!("\n{}", st(&indent));
            let mut text: Text = cs(&lines.join(&sep));
            let old = sl(source, start, stop);
            let trimmed = rstrip(old);
            if text == trimmed {
                continue;
            }
            text.extend_from_slice(sl(source, start + trimmed.len(), stop));
            let opening = part.opening + 1;
            let declare = cs(&format!("\n    {} {early};\n    {} {late};", st(&first.0.kind), st(&second.0.kind)));
            let v = (FAMILY.to_string(), edit(source, &[(opening, opening, declare), (start, stop, text)]));
            if !out.contains(&v) {
                out.push(v);
            }
        }
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_run_load_fence.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
