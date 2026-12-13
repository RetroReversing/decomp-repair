//! doubled_division_sign.py: m2c's signed division by a constant with the sign correction written twice, back as `%`.
//! `variants(source, name, header)` answers `Err(Ni)` (ni) where Python's `int(divisor, 0)` raises (a decimal with a
//! leading zero) or the divisor does not fit 128 bits. `_arguments` and `_blank` are the stray_global_call_argument ones.
use super::csource::{strip, sub_with};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "doubled_division_sign";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"0[xX][0-9a-fA-F]+|[0-9]+";
const SIGN: &str = r"(?:0[xX]1[fF]|31)";
const CAST: &str = r"(?:\(\s*s32\s*\)\s*)?";
const KEYWORDS: [&str; 7] = ["if", "while", "for", "switch", "return", "sizeof", "do"];

/// Python raised, or the number is huge: keep the Python.
pub struct Ni;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn blank(text: &[char]) -> Text {
    let r = rx(&[&cs(r#"/\*.*?\*/|//[^\n]*|"(?:\\.|[^"\\\n])*"|'(?:\\.|[^'\\\n])*'"#)], DOTALL);
    sub_with(&r, text, |t, m| t[m[0].unwrap()..m[1].unwrap()].iter().map(|&c| if c == '\n' { c } else { ' ' }).collect())
}

fn arguments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i32, start);
    for index in start..end {
        let c = clean[index];
        if "([{".contains(c) {
            depth += 1;
        }
        if ")]}".contains(c) {
            depth -= 1;
        }
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if !strip(slice(clean, begin, end)).is_empty() {
        spans.push((begin, end));
    }
    spans
}

type Site = (usize, usize, Vec<(usize, usize)>);

fn prototype(clean: &[char], limit: usize, callee: &[char]) -> Option<Site> {
    let mut found = None;
    let r = re_m(&format!(r"^[^\n;{{}}()]*\b{}\s*\(", esc(callee)));
    let ws = re(r"\s*;");
    for hit in r.find_all(slice(clean, 0, limit)) {
        let he = hit[1].unwrap();
        let Some(end) = close(clean, he - 1, '(', ')') else { continue };
        if end == 0 || ws.match_at(slice(clean, end, clean.len()), 0).is_none() {
            continue;
        }
        found = Some((he, end - 1, arguments(clean, he, end - 1)));
    }
    found
}

fn number(divisor: &[char]) -> Result<u128, Ni> {
    match int0(divisor) {
        Ok(Some(n)) => Ok(n),
        _ => Err(Ni),
    }
}

fn assigned_once(body: &[char], name: &[char]) -> bool {
    let n = esc(name);
    re(&format!(
        r"(?<![\w.>]){n}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{n}\b|(?<![\w.>]){n}\s*(?:\+\+|--)|(?&)\s*{n}\b(?!\s*[.\[])"
    ))
    .find_all(body)
    .len()
        == 1
}

fn copies(body: &[char], name: &[char]) -> BTreeSet<Text> {
    let mut names: BTreeSet<Text> = BTreeSet::new();
    names.insert(name.to_vec());
    let copy = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*;"));
    for hit in copy.find_all(body) {
        let (to, of) = (group(body, &hit, 1), group(body, &hit, 2));
        for (one, other) in [(to, of), (of, to)] {
            if other == name && assigned_once(body, to) {
                names.insert(one.to_vec());
            }
        }
    }
    names
}

fn alternatives(names: &BTreeSet<Text>) -> String {
    let mut v: Vec<String> = names.iter().map(|n| esc(n)).collect();
    v.sort_by_key(|s| std::cmp::Reverse(s.chars().count()));
    format!("(?:{})(?!\\w)", v.join("|"))
}

fn correct(text: &[char], quotient: Option<&[char]>, dividend: &[char], copies: &BTreeSet<Text>, divisor: &[char]) -> Result<(Text, usize), Ni> {
    let value = alternatives(copies);
    let d = st(divisor);
    let inline = format!(r"\(\s*{}\s*/\s*{d}\s*\)", esc(dividend));
    let held = match quotient {
        Some(q) => format!(r"(?:{}(?!\w)|{inline})", esc(q)),
        None => inline.clone(),
    };
    let shifted = format!(r"{CAST}\(\s*{CAST}{value}\s*>>\s*{SIGN}\s*\)");
    let corrected = re(&format!(r"\(\s*({held})\s*-\s*{shifted}\s*\)"));
    let count = corrected.find_all(text).len();
    let text = sub_with(&corrected, text, |t, m| group(t, m, 1).to_vec());
    if count == 0 {
        return Ok((text, 0));
    }
    let n = number(divisor)?;
    let product = format!(r"(?:\(\s*(?:{held})\s*\*\s*{d}\s*\)|\(\s*{d}\s*\*\s*(?:{held})\s*\))");
    let remainder = re(&format!(r"\(\s*({value})\s*-\s*{product}\s*\)"));
    let text = sub_with(&remainder, &text, |t, m| cs(&format!("({} % {n})", st(group(t, m, 1)))));
    let bare = re(&format!(r"(?<=[=(,])(\s*)({value})\s*-\s*{product}(?=\s*[;),])"));
    let text = sub_with(&bare, &text, |t, m| cs(&format!("{}{} % {n}", st(group(t, m, 1)), st(group(t, m, 2)))));
    Ok((text, count))
}

fn unwrapped(text: &[char]) -> Text {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close(&text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    text
}

fn leftover(argument: &[char], held: &BTreeSet<Text>, divisor: &[char]) -> Result<bool, Ni> {
    let mut text = unwrapped(argument);
    let n = number(divisor)?;
    let spelled = format!(r"(?:{}|{n}|0x{n:X})", st(divisor));
    let pattern = cs(&format!(r"(.+?)\s*\*\s*{spelled}|{spelled}\s*\*\s*(.+)"));
    if let Some(m) = fullmatch(&[&pattern], 0, &text) {
        let pick = match (m[2], m[3]) {
            (Some(a), Some(b)) => Some(text[a..b].to_vec()),
            _ => match (m[4], m[5]) {
                (Some(a), Some(b)) => Some(text[a..b].to_vec()),
                _ => None,
            },
        };
        text = unwrapped(&pick.unwrap());
    }
    Ok(held.contains(&text))
}

fn drop_leftovers(source: &[char], name: &[char], header_clean: &[char], held: &BTreeSet<Text>, divisor: &[char]) -> Result<Text, Ni> {
    let Some(part) = view(source, name) else { return Ok(source.to_vec()) };
    let clean = &part.clean;
    let mut calls: Vec<(Text, Vec<Site>)> = vec![];
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    for hit in finditer(&call, clean, part.opening + 1, part.end) {
        let callee = group(clean, &hit, 1).to_vec();
        if KEYWORDS.iter().any(|k| callee == cs(k)) {
            continue;
        }
        let he = hit[1].unwrap();
        let Some(end) = close(clean, he - 1, '(', ')') else { continue };
        if end == 0 {
            continue;
        }
        let site = (he, end - 1, arguments(clean, he, end - 1));
        match calls.iter_mut().find(|(c, _)| *c == callee) {
            Some((_, v)) => v.push(site),
            None => calls.push((callee, vec![site])),
        }
    }
    let mut edits: Vec<Edit> = vec![];
    for (callee, sites) in &calls {
        let declared = re(&format!(r"(?<![\w.>]){}\s*\(\s*([^)\s]*)", esc(callee))).search(header_clean, 0);
        if let Some(d) = declared {
            let first = group(header_clean, &d, 1);
            if !(first.is_empty() || first == &cs("void")[..]) {
                continue;
            }
        }
        let mut drop: Vec<Edit> = vec![];
        for (start, end, spans) in sites {
            if spans.is_empty() {
                continue;
            }
            let mut all = true;
            for &(a, b) in spans {
                if !leftover(slice(source, a, b), held, divisor)? {
                    all = false;
                    break;
                }
            }
            if all {
                drop.push((*start, *end, vec![]));
            }
        }
        if drop.is_empty() {
            continue;
        }
        let kept = drop.len();
        edits.extend(drop);
        if let Some(p) = prototype(clean, part.opening, callee) {
            if !p.2.is_empty() && strip(slice(clean, p.0, p.1)) != &cs("void")[..] && kept == sites.len() {
                edits.push((p.0, p.1, cs("void")));
            }
        }
    }
    Ok(if edits.is_empty() { source.to_vec() } else { edit(source, &edits) })
}

fn without_unread(source: &[char], name: &[char], locals: &[Text]) -> Text {
    let mut source = source.to_vec();
    'again: loop {
        let Some(part) = view(&source, name) else { return source };
        for local in locals {
            let l = esc(local);
            let writes = re_m(&format!(r"^[ \t]*{l}\s*=(?!=)[^;{{}}\n]*;[ \t]*\n")).find_all(&part.clean);
            let read = re(&format!(r"(?<![\w.>]){l}(?!\w)"));
            let reads = read.find_all(part.body()).len();
            let declared = re_m(&format!(r"^[ \t]*(?:{IDENT}[ \t*]+)+{l}\s*;")).find_all(part.body()).len();
            let own: usize = writes.iter().map(|w| read.find_all(slice(&part.clean, w[0].unwrap(), w[1].unwrap())).len()).sum();
            let call = re(&format!(r"(?!(?:s32|u32|s16|u16|s8|u8)\b){IDENT}\s*\("));
            let calls = writes.iter().any(|w| {
                let g = slice(&part.clean, w[0].unwrap(), w[1].unwrap());
                g.contains(&'(') && call.search(g, 0).is_some()
            });
            if !writes.is_empty() && declared == 1 && reads == own + declared && !calls {
                let edits: Vec<Edit> = writes.iter().map(|w| (w[0].unwrap(), w[1].unwrap(), vec![])).collect();
                source = edit(&source, &edits);
                continue 'again;
            }
        }
        return source;
    }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(String, Text)>, Ni> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(&format!(r">>\s*{SIGN}\b")).search(part.body(), 0).is_none() {
        return Ok(vec![]);
    }
    let body = part.body();
    let mut sites: Vec<(Option<Text>, Text, Text)> = vec![];
    let quotient_re = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*/\s*({NUMBER})\s*;"));
    for hit in quotient_re.find_all(body) {
        let q = group(body, &hit, 1);
        if assigned_once(body, q) {
            sites.push((Some(q.to_vec()), group(body, &hit, 2).to_vec(), group(body, &hit, 3).to_vec()));
        }
    }
    let inline_re = re(&format!(r"\(\s*({IDENT})\s*/\s*({NUMBER})\s*\)\s*-\s*{CAST}\("));
    for hit in inline_re.find_all(body) {
        sites.push((None, group(body, &hit, 1).to_vec(), group(body, &hit, 2).to_vec()));
    }
    let mut unique = vec![];
    for s in sites {
        if !unique.contains(&s) {
            unique.push(s);
        }
    }
    let mut text = source.to_vec();
    let mut held: BTreeSet<Text> = BTreeSet::new();
    let mut locals: Vec<Text> = vec![];
    let mut applied: Vec<Text> = vec![];
    for (quotient, dividend, divisor) in &unique {
        let n = number(divisor)?;
        if n < 3 || n & (n - 1) == 0 {
            continue;
        }
        let Some(current) = view(&text, name) else { return Ok(vec![]) };
        let (inner, count) = correct(slice(&text, current.opening, current.end), quotient.as_deref(), dividend, &copies(current.body(), dividend), divisor)?;
        if count == 0 {
            continue;
        }
        let mut next = slice(&text, 0, current.opening).to_vec();
        next.extend(inner);
        next.extend_from_slice(&text[current.end.min(text.len())..]);
        text = next;
        let names: BTreeSet<Text> = match quotient {
            Some(q) => [q.clone()].into(),
            None => [cs(&format!("{} / {}", st(dividend), st(divisor)))].into(),
        };
        let mut products: BTreeSet<Text> = BTreeSet::new();
        if let Some(q) = quotient {
            let Some(now) = view(&text, name) else { return Err(Ni) };
            let pr = re(&format!(r"(?<![\w.>])({IDENT})\s*=\s*\(?\s*{}\s*\*\s*{}\s*\)?\s*;", esc(q), st(divisor)));
            let b = now.body();
            for hit in pr.find_all(b) {
                products.insert(group(b, &hit, 1).to_vec());
            }
        }
        held.extend(names);
        held.extend(products.iter().cloned());
        locals.extend(products.iter().cloned());
        if let Some(q) = quotient {
            locals.push(q.clone());
        }
        applied.push(divisor.clone());
    }
    if text == source {
        return Ok(vec![]);
    }
    let mut out: Vec<Text> = vec![text.clone()];
    let mut dropped = text.clone();
    let mut seen: Vec<Text> = vec![];
    let header_clean = blank(header);
    for divisor in &applied {
        if seen.contains(divisor) {
            continue;
        }
        seen.push(divisor.clone());
        dropped = drop_leftovers(&dropped, name, &header_clean, &held, divisor)?;
    }
    if dropped != text {
        out.push(dropped.clone());
    }
    let trimmed = without_unread(&dropped, name, &locals);
    if trimmed != dropped {
        out.push(trimmed);
    }
    let mut uniq: Vec<Text> = vec![];
    for o in out {
        if !uniq.contains(&o) {
            uniq.push(o);
        }
    }
    Ok(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "doubled_division_sign.variants" => match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            Err(Ni) => Some("ni".to_string()),
        },
        _ => None,
    }
}
