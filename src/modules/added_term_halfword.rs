//! added_term_halfword.py: an added `(x << k) - C` term kept apart from its constant, by a halfword conversion.
//! Complete for every argument; where the Python raises (an octal literal with an 8 or 9, a literal beyond 128 bits) the
//! answer is `ni`.
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, slice, slice_from};
use super::wave3_m_util::strip;
use super::{cs, escape};

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
type R<T> = Result<T, ()>;
type Site = (usize, usize, Text);

const FAMILY: &str = "added_term_halfword";
const LIMIT: usize = 8;
const BYTE: &str = r"(?:u8|s8|(?:unsigned|signed)\s+char)";

fn txt(t: &[char]) -> String { t.iter().collect() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }
fn grp<'a>(t: &'a [char], c: &Caps, k: usize) -> Option<&'a [char]> {
    match (c[2 * k], c[2 * k + 1]) { (Some(a), Some(b)) => Some(&t[a..b]), _ => None }
}

/// `_number(text)`; `Err` when the Python raises or the value exceeds 128 bits.
fn number(text: &[char]) -> R<i128> {
    let mut end = text.len();
    while end > 0 && "uUlL".contains(text[end - 1]) { end -= 1; }
    let t = &text[..end];
    let s = txt(t);
    let lower: String = s.chars().take(2).collect::<String>().to_lowercase();
    if lower == "0x" { return i128::from_str_radix(&s[2..], 16).map_err(|_| ()); }
    if t.len() > 1 && t[0] == '0' { return i128::from_str_radix(&s, 8).map_err(|_| ()); }
    s.parse::<i128>().map_err(|_| ())
}

fn atom_pattern() -> String {
    format!(r"(?:\(\s*{BYTE}\s*\)\s*{IDENT}|\(\s*\(\s*{BYTE}\s*\)\s*{IDENT}\s*\)|\(\s*{IDENT}\s*&\s*0[xX][fF][fF]\s*\)|{IDENT})")
}

/// `_largest(atom, scope)`.
fn largest(atom: &[char], scope: &[char]) -> Option<i128> {
    if let Some(c) = re(&format!(r"\(\s*({BYTE})\s*\)")).search(atom, 0) {
        return Some(if atom[c[2].unwrap()] == 's' { 128 } else { 255 });
    }
    if atom.contains(&'&') { return Some(255); }
    let d = re(&format!(r"\b({BYTE})\s+(?:{IDENT}\s*,\s*)*{}\s*(?=[,;=)])", txt(atom))).search(scope, 0)?;
    Some(if scope[d[2].unwrap()] == 's' { 128 } else { 255 })
}

fn rstrip_ws(t: &[char]) -> &[char] { super::wave3_m_util::rstrip(t) }

/// `_added(clean, at)`.
fn added(clean: &[char], at: usize) -> bool {
    let before = rstrip_ws(&clean[..at.min(clean.len())]);
    let ends = |p: &str| before.ends_with(&cs(p));
    ends("+") && !ends("++") && re(r"[\w)\]]$").search(rstrip_ws(&before[..before.len() - 1]), 0).is_some()
}

/// `_opening(clean, closing)`.
pub fn opening(clean: &[char], closing: usize) -> Option<usize> {
    let mut depth = 0i64;
    for at in (0..=closing).rev() {
        depth += (clean[at] == ')') as i64 - (clean[at] == '(') as i64;
        if depth == 0 { return Some(at); }
    }
    None
}

/// `_sites(part, name)`.
fn sites(part: &View, name: &[char]) -> R<Vec<Site>> {
    let clean = &part.clean;
    let sig = re(&format!(r"\b{}\s*\([^{{}};]*\)\s*$", txt(&escape(name)))).search(slice(clean, 0, part.opening), 0);
    let scope = slice(clean, sig.map_or(part.opening, |s| s[0].unwrap()), part.end);
    let shifted = re(&format!(r"(\(\s*)?(?<![\w.])({})\s*(<<|\*)\s*({NUMBER})\b(?(1)\s*\)|)", atom_pattern()));
    let minus_re = re(&format!(r"\s*([-+])\s*({NUMBER})(?!\s*(?:\*|/|%|<<|>>))(?![\w.])"));
    let mut out = vec![];
    for hit in finditer(&shifted, clean, part.opening, part.end) {
        let atom = grp(clean, &hit, 2).unwrap();
        let Some(largest) = largest(atom, scope) else { continue };
        let op = grp(clean, &hit, 3).unwrap();
        let factor = number(grp(clean, &hit, 4).unwrap())?;
        let factor = if op == ['<', '<'] && factor < 16 { Some(1i128 << factor) } else if op == ['*'] { Some(factor) } else { None };
        let Some(factor) = factor else { continue };
        let (start, term_end) = (hit[0].unwrap(), hit[1].unwrap());
        let mut minus = minus_re.match_at(clean, term_end);
        let mut wrapper = None;
        if hit[2].is_none() {
            if op != ['*'] || minus.is_none() || re(r"[(+]\s*$").search(slice(clean, part.opening, start), 0).is_none() { continue; }
        }
        if minus.is_none() {
            let Some(shut) = re(r"\s*\)").match_at(clean, term_end) else { continue };
            if !added(clean, start) { continue; }
            minus = minus_re.match_at(clean, shut[1].unwrap());
            wrapper = opening(clean, shut[1].unwrap() - 1);
            if minus.is_none() || wrapper.is_none() || re(r"[\w\]]\s*$").search(slice(clean, 0, wrapper.unwrap()), 0).is_some() { continue; }
        }
        let minus = minus.unwrap();
        let c = number(grp(clean, &minus, 2).unwrap())?;
        if largest.checked_mul(factor).and_then(|v| v.checked_add(c)).ok_or(())? > 0x7FFF { continue; }
        let source = &part.source;
        let term = slice(source, start, term_end);
        let value = cat(&[&cs("(s16) ("), term, &cs(" "), grp(clean, &minus, 1).unwrap(), &cs(" "), grp(source, &minus, 2).unwrap(), &cs(")")]);
        if let Some(w) = wrapper {
            let plus = clean[w..start.max(w)].iter().rposition(|&ch| ch == '+').map(|p| p + w);
            let left_end = match plus { Some(p) => p, None => source.len().saturating_sub(1) };
            let left = rstrip_ws(slice(source, w + 1, left_end));
            out.push((w, minus[1].unwrap(), cat(&[&cs("("), left, &cs(" + "), &value, &cs(")")])));
        } else if added(clean, start) {
            out.push((start, minus[1].unwrap(), value));
        } else {
            let Some(outer) = re(r"\(\s*$").search(slice(clean, 0, start), part.opening) else { continue };
            let o = outer[0].unwrap();
            if !added(clean, o) { continue; }
            let Some(shut) = close(clean, o, '(', ')') else { continue };
            if !strip(slice(clean, minus[1].unwrap(), shut - 1)).is_empty() { continue; }
            out.push((o, shut, value));
        }
    }
    Ok(out)
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let found = sites(&part, name).ok()?;
    if found.is_empty() { return Some(vec![]); }
    let mut out = vec![];
    if found.len() > 1 { out.push((cs(FAMILY), edit(source, &found))); }
    for site in found.iter().take(LIMIT) { out.push((cs(FAMILY), edit(source, std::slice::from_ref(site)))); }
    let _ = slice_from;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "added_term_halfword.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
