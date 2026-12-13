//! compound_operand_split.py: `v = a op b;` written as `v = a; v op= b;`.
//!
//! Non-ASCII letters: Python's `isalnum`/`\w` and Rust's `is_alphanumeric` agree on the characters the generators produce.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const FAMILY: &str = "compound_operand_split";
pub const ID: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 24;

pub type Parts = (Vec<char>, char, Vec<char>);

fn is_word(c: char) -> bool { c.is_alphanumeric() || c == '_' }
fn operand_end(c: char) -> bool { is_word(c) || c == ')' || c == ']' }

pub fn declared(text: &[char], types: &Regex) -> Vec<Vec<char>> {
    let id = [cs(ID)];
    let mut out: Vec<Vec<char>> = vec![];
    for hit in types.find_all(text) {
        for part in grp(text, &hit, 1).unwrap().split(|&c| c == ',') {
            let first = part.split(|&c| c == '=').next().unwrap();
            let name = strip(first);
            if fullmatch(&[&id[0]], 0, name).is_some() && !out.iter().any(|o| o == name) { out.push(name.to_vec()); }
        }
    }
    out
}

pub fn split(rhs: &[char]) -> Option<Parts> {
    let (mut depth, mut found, mut prev): (i64, Vec<usize>, Option<char>) = (0, vec![], None);
    let at = |i: usize| rhs.get(i).copied();
    for (i, &c) in rhs.iter().enumerate() {
        if c == '(' || c == '[' { depth += 1; } else if c == ')' || c == ']' { depth -= 1; } else if depth == 0 && !py_isspace(c) {
            let nxt = at(i + 1);
            if (c == '+' || c == '-') && nxt == Some(c) { return None; }
            if c == '-' && nxt == Some('>') { prev = Some(c); continue; }
            if "*/+-".contains(c) {
                if nxt == Some('=') { return None; }
                let exponent = (c == '+' || c == '-') && prev.map_or(true, |p| p == 'e' || p == 'E')
                    && rx(&[&cs(r"\d[eE]$")], 0).search(&rhs[..i], 0).is_some();
                if prev.is_some_and(operand_end) && !exponent { found.push(i); }
            } else if !(c.is_alphanumeric() || c == '_' || c == '.' || (c == '>' && prev == Some('-'))) {
                return None;
            }
        }
        if !py_isspace(c) { prev = Some(c); }
    }
    if depth != 0 || found.is_empty() || (found.len() > 1 && found.iter().any(|&i| rhs[i] == '+' || rhs[i] == '-')) { return None; }
    let l = *found.last().unwrap();
    Some((strip(&rhs[..l]).to_vec(), rhs[l], strip(&rhs[l + 1..]).to_vec()))
}

fn split_bits(rhs: &[char]) -> Option<Parts> {
    let (mut depth, mut found, mut prev): (i64, Vec<usize>, Option<char>) = (0, vec![], None);
    for (i, &c) in rhs.iter().enumerate() {
        if c == '(' || c == '[' { depth += 1; } else if c == ')' || c == ']' { depth -= 1; } else if depth == 0 {
            if "?:=!".contains(c) { return None; }
            if c == '<' || c == '>' {
                let nxt_not_c = rhs.get(i + 1) != Some(&c);
                let prev_ok = i == 0 || (rhs[i - 1] != c && rhs[i - 1] != '-');
                if nxt_not_c && prev_ok { return None; }
            }
            if "&|^".contains(c) && prev.is_some_and(operand_end) {
                if rhs.get(i + 1) == Some(&c) { return None; }
                found.push(i);
            }
        }
        if !py_isspace(c) { prev = Some(c); }
    }
    if depth != 0 || found.is_empty() { return None; }
    let l = *found.last().unwrap();
    if found.iter().any(|&i| rhs[i] != rhs[found[0]]) { return None; }
    if rstrip(&rhs[..l]).ends_with(&['*', ')'][..]) { return None; }
    Some((strip(&rhs[..l]).to_vec(), rhs[l], strip(&rhs[l + 1..]).to_vec()))
}

fn byte_symbols(clean: &[char]) -> (Vec<Vec<char>>, Vec<Vec<char>>) {
    let bytes = rx(&[&cs(r"\bextern\s+(?:u8|s8|char|unsigned\s+char|signed\s+char)\s+([^;(){}*]+);")], 0);
    let one = cs(&format!(r"\s*({ID})\s*(\[\s*\w*\s*\])?\s*"));
    let (mut arrays, mut scalars): (Vec<Vec<char>>, Vec<Vec<char>>) = (vec![], vec![]);
    for hit in bytes.find_all(clean) {
        for part in grp(clean, &hit, 1).unwrap().split(|&c| c == ',') {
            if let Some(m) = fullmatch(&[&one], 0, part) {
                let n = grp(part, &m, 1).unwrap().to_vec();
                let set = if grp(part, &m, 2).is_some() { &mut arrays } else { &mut scalars };
                if !set.contains(&n) { set.push(n); }
            }
        }
    }
    (arrays, scalars)
}

fn address(operand: &[char], arrays: &[Vec<char>], scalars: &[Vec<char>]) -> Option<Vec<char>> {
    let cast = rx(&[&cs(r"\(\s*(?:s32|u32|int|unsigned\s+int)\s*\)\s*")], 0);
    if let Some(c) = cast.match_at(operand, 0) {
        let rest = &operand[c[1].unwrap()..];
        let single = cs(&format!(r"(?&)?\s*{ID}(?:\[\w]+\])?|\(.*\)|0x[0-9A-Fa-f]+|\d+"));
        return if fullmatch(&[&single], 0, rest).is_some() { Some(operand.to_vec()) } else { None };
    }
    if arrays.iter().any(|a| a == operand) || (operand.first() == Some(&'&') && scalars.iter().any(|s| s.as_slice() == strip(&operand[1..]))) {
        return Some(join(&[&cs("(s32) "), operand]));
    }
    None
}

fn split_difference(rhs: &[char], arrays: &[Vec<char>], scalars: &[Vec<char>]) -> Option<Parts> {
    let (mut depth, mut found) = (0i64, vec![]);
    for (i, &c) in rhs.iter().enumerate() {
        if c == '(' || c == '[' { depth += 1; } else if c == ')' || c == ']' { depth -= 1; } else if depth == 0 && "+-*/&|^<>?=".contains(c) {
            let before = rstrip(&rhs[..i]);
            if c == '&' {
                let mut b = before;
                while b.last() == Some(&'-') { b = &b[..b.len() - 1]; }
                if strip(b).is_empty() { continue; }
                if before.last() == Some(&'-') || before.last() == Some(&')') { continue; }
            }
            if c != '-' || matches!(rhs.get(i + 1), Some('-') | Some('=') | Some('>')) { return None; }
            found.push(i);
        }
    }
    if depth != 0 || found.len() != 1 { return None; }
    let left = address(strip(&rhs[..found[0]]), arrays, scalars)?;
    let right = address(strip(&rhs[found[0] + 1..]), arrays, scalars)?;
    Some((left, '-', right))
}

fn has_word(t: &[char], name: &[char]) -> bool { rx(&[&cs(r"\b"), name, &cs(r"\b")], 0).search(t, 0).is_some() }
fn has_call(t: &[char]) -> bool { rx(&[&cs(ID), &cs(r"\s*\(")], 0).search(t, 0).is_some() }

fn word_operand(o: &[char], name: &[char]) -> bool {
    !o.is_empty() && !has_word(o, name) && !has_call(o) && rx(&[&cs(r"[=?]|&&|\|\||\+\+|--")], 0).search(o, 0).is_none()
}
pub fn simple(o: &[char], name: &[char]) -> bool {
    !o.is_empty() && !has_word(o, name) && !has_call(o) && rx(&[&cs(r"[=<!&|?]|(?<!-)>|\+\+|--")], 0).search(o, 0).is_none()
}

pub fn paren(t: &[char]) -> Vec<char> {
    if fullmatch(&[&cs(r"-?[\w.]+")], 0, t).is_some() { t.to_vec() } else { join(&[&cs("("), t, &cs(")")]) }
}

struct Child { start: usize, end: usize, forms: Vec<Vec<char>> }

fn children(clean: &[char], lo: usize, hi: usize, floats: &[Vec<char>], words: &[Vec<char>], symbols: &(Vec<Vec<char>>, Vec<Vec<char>>)) -> Vec<Child> {
    let statement = rx(&[&cs(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=\s*([^;{{}}=]+);"))], 0);
    let paren_one = rx(&[&cs(r"^\(\s*(-?\s*[\w.]+)\s*\)$")], 0);
    let mut out: Vec<Child> = vec![];
    for hit in finditer(&statement, clean, lo, hi) {
        let name = grp(clean, &hit, 2).unwrap();
        let rhs = strip(grp(clean, &hit, 3).unwrap());
        let is_float = floats.iter().any(|f| f == name);
        let is_word_ = words.iter().any(|f| f == name);
        let parts = if is_float { split(rhs) } else if is_word_ { split_bits(rhs) } else { continue };
        let parts = if is_word_ && parts.is_none() { split_difference(rhs, &symbols.0, &symbols.1) } else { parts };
        let Some((left, op, right)) = parts else { continue };
        let left = match paren_one.search(&left, 0) { Some(m) => grp(&left, &m, 1).unwrap().to_vec(), None => left };
        let ok = |o: &[char]| if is_float { simple(o, name) } else { word_operand(o, name) };
        if !ok(&left) || !ok(&right) { continue; }
        let ws = grp(clean, &hit, 1).unwrap();
        let indent = match ws.iter().rposition(|&c| c == '\n') { Some(p) => &ws[p + 1..], None => ws };
        let mut pairs = vec![(&left, &right)];
        if "+*&|^".contains(op) { pairs.push((&right, &left)); }
        let forms = pairs.iter().map(|(a, b)| join(&[name, &cs(" = "), a, &cs(";\n"), indent, name, &cs(" "), &[op], &cs("= "), &paren(b), &cs(";")])).collect();
        out.push(Child { start: hit[4].unwrap(), end: hit[1].unwrap(), forms });
    }
    let load = rx(&[&cs(r"->|\[|\*\s*\(")], 0);
    out.sort_by_key(|c| {
        let first = &c.forms[0];
        let head = first.split(|&x| x == ';').next().unwrap();
        load.search(head, 0).is_none()
    });
    out.truncate(LIMIT);
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', span.0, span.1) else { return vec![] };
    if rx(&[&cs(r"\bvolatile\b")], 0).search(&clean[span.0..span.1], 0).is_some() { return vec![]; }
    let body = &clean[span.0..span.1];
    let ty = rx(&[&cs(r"\b(?:f32|float|f64|double)\b([^;(){}]*);")], 0);
    let wty = rx(&[&cs(r"\b(?:unsigned\s+int|u32|s32|int)\b([^;(){}]*);")], 0);
    let found = children(&clean, opening, span.1, &declared(body, &ty), &declared(body, &wty), &byte_symbols(&clean));
    let fam = cs(FAMILY);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for c in &found {
        for t in &c.forms { out.push((fam.clone(), join(&[&source[..c.start], t, &source[c.end..]]))); }
    }
    if found.len() > 1 {
        let mut order: Vec<&Child> = found.iter().collect();
        order.sort_by(|a, b| b.start.cmp(&a.start));
        let mut src = source.to_vec();
        for c in order { src = join(&[&src[..c.start], &c.forms[0], &src[c.end..]]); }
        out.push((fam.clone(), src));
    }
    out.retain(|x| x.1 != source);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_operand_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
