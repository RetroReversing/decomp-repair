//! argument_comma_store.py: a store written just before a call, moved into the call's argument list as a comma operand.
//! `None` (keep the Python): an offset literal Python's `int(text, 0)` rejects (a leading-zero decimal such as `010`)
//! or one that does not fit an `i128`.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close, group, lstrip, re, slice, span};
use super::{cs, escape};

type Text = Vec<char>;

/// `SUNK`.
pub const SUNK: &str = "argument_comma_store";
const LIMIT: usize = 24;
const NOT_CALLS: [&str; 8] = ["if", "while", "for", "switch", "return", "sizeof", "do", "M2C_FIELD"];

fn width(t: &[char]) -> Option<i128> {
    Some(match t.iter().collect::<String>().as_str() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "int" | "f32" | "float" => 4,
        _ => return None,
    })
}

/// `int(text.rstrip('uUlL'), 0)`; `Err` where Python raises or the value does not fit.
fn int0(t: &[char]) -> Result<i128, ()> {
    let mut end = t.len();
    while end > 0 && matches!(t[end - 1], 'u' | 'U' | 'l' | 'L') { end -= 1; }
    let mut t = &t[..end];
    let neg = t.first() == Some(&'-');
    if neg { t = &t[1..]; }
    let s: String = t.iter().collect();
    let v = if s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        i128::from_str_radix(&s[2..], 16).map_err(|_| ())?
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return Err(()); }
        s.parse::<i128>().map_err(|_| ())?
    };
    Ok(if neg { -v } else { v })
}

/// A field access: `(base, byte range, member)`.
type Place = (Text, Option<(i128, i128)>, Option<Text>);

/// `_place(text)`: `Err` is a Python exception; `Ok(None)` is no place.
fn place(text: &[char]) -> Result<Option<Place>, ()> {
    let text = strip(text);
    if let Some(m) = re(&format!(r"(?:M2C_FIELD\(\s*({IDENT})\s*,\s*({IDENT})\s*\*\s*,\s*(-?{NUMBER})\s*\))\Z")).match_at(text, 0) {
        let Some(w) = width(group(text, &m, 2)) else { return Ok(None) };
        let offset = int0(group(text, &m, 3))?;
        return Ok(Some((group(text, &m, 1).to_vec(), Some((offset, offset + w)), None)));
    }
    if let Some(m) = re(&format!(r"(?:({IDENT})\s*->\s*({IDENT}))\Z")).match_at(text, 0) {
        return Ok(Some((group(text, &m, 1).to_vec(), None, Some(group(text, &m, 2).to_vec()))));
    }
    Ok(None)
}

fn apart(stored: &Place, read: &Place) -> bool {
    if stored.0 != read.0 { return false; }
    if let (Some(s), Some(r)) = (stored.1, read.1) {
        return s.1 <= r.0 || r.1 <= s.0;
    }
    matches!((&stored.2, &read.2), (Some(a), Some(b)) if a != b)
}

fn constant(t: &[char]) -> bool {
    re(&format!(r"(?:-?(?:{NUMBER}|{NUMBER}?\.[0-9]*f?))\Z")).match_at(t, 0).is_some()
}

fn harmless(text: &[char], stored: &Place, body: &[char]) -> Result<bool, ()> {
    let stripped = strip(text);
    let casts = re(r"^(?:\(\s*(?:s|u)(?:8|16|32)\s*\)\s*)+").search(stripped, 0);
    let text = match casts { Some(m) => &stripped[m[1].unwrap()..], None => stripped };
    if constant(text) { return Ok(true); }
    if re(&format!(r"(?:{IDENT})\Z")).match_at(text, 0).is_some() {
        let t: String = escape(text).iter().collect();
        return Ok(re(&format!(r"\b{IDENT}[\s*]+{t}\s*[;=,)\[]")).search(body, 0).is_some());
    }
    Ok(match place(text)? { Some(p) => apart(stored, &p), None => false })
}

/// `_arguments(clean, opening, closing)`.
fn arguments(clean: &[char], opening: usize, closing: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut start) = (vec![], 0i64, opening + 1);
    for at in opening + 1..closing {
        let c = clean[at];
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if depth == 0 && c == ',' {
            spans.push((start, at));
            start = at + 1;
        }
    }
    spans.push((start, closing));
    spans
}

/// `variants(source, name)`; `None` where Python would raise.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let clean = &part.clean;
    let body = slice(clean, 0, part.end);
    let call_re = re(&format!(r"(\s*(?:{IDENT}\s*=\s*)?)({IDENT})\s*\("));
    let mut found: Vec<(Text, Text)> = vec![];
    for call_at in part.opening + 1..part.end.saturating_sub(1) {
        if clean[call_at] != ';' { continue; }
        let start = [';', '{', '}'].iter().map(|&c| {
            (part.opening..call_at).rev().find(|&i| clean[i] == c).map_or(-1, |i| i as isize)
        }).max().unwrap() + 1;
        let start = start as usize;
        let store = &clean[start..call_at];
        let Some(eq) = store.iter().position(|&c| c == '=') else { continue };
        if !constant(strip(&store[eq + 1..])) { continue; }
        let Some(stored) = place(&store[..eq]).ok()? else { continue };
        let Some(call) = call_re.match_at(clean, call_at + 1) else { continue };
        let callee: String = group(clean, &call, 2).iter().collect();
        if NOT_CALLS.contains(&callee.as_str()) { continue; }
        let opening = span(&call, 0).1 - 1;
        let Some(closing) = close(clean, opening, '(', ')') else { continue };
        if closing == 0 { continue; }
        let closing = closing - 1;
        if re(r"\s*;").match_at(slice(clean, closing + 1, clean.len()), 0).is_none() { continue; }
        let spans = arguments(clean, opening, closing);
        let mut ok = true;
        for &(a, b) in &spans {
            if !harmless(&clean[a..b], &stored, body).ok()? { ok = false; break; }
        }
        if !ok { continue; }
        let first = start + store.len() - lstrip(store).len();
        let after = call_at + 1;
        let statement = strip(slice(source, first, after - 1)).to_vec();
        for &(a, b) in spans.iter().rev() {
            let argument = slice(source, a, b);
            if strip(argument).is_empty() { continue; }
            let lead = &argument[..argument.len() - lstrip(argument).len()];
            let mut wrapped: Text = lead.to_vec();
            wrapped.push('(');
            wrapped.extend_from_slice(&statement);
            wrapped.extend(cs(", "));
            wrapped.extend_from_slice(strip(argument));
            wrapped.push(')');
            let mut rest = after;
            while rest < source.len() && matches!(source[rest], ' ' | '\t' | '\r' | '\n') { rest += 1; }
            found.push((cs(SUNK), edit(source, &[(first, rest, vec![]), (a, b, wrapped)])));
            if found.len() >= LIMIT { return Some(found); }
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "argument_comma_store.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
