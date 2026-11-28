//! field_increment_reread.py: a place incremented through a temporary that is read again, written as `+=` with the
//! later reads re-reading it. `None` (keep the Python): an offset literal Python's `int(text, 0)` rejects (`010`) or one
//! that does not fit an `i128`.
use super::csource::{blank, strip, sub};
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{close, group, re, re_m, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "field_increment_reread";
const LIMIT: usize = 6;
const WORD: &str = r"(?:s32|u32|int|long|unsigned|unsigned\s+int|signed\s+int|M2C_UNK)";

fn full(pattern: &str, t: &[char]) -> bool {
    re(&format!(r"(?:{pattern})\Z")).match_at(t, 0).is_some()
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn int0(t: &[char]) -> Result<i128, ()> {
    let mut end = t.len();
    while end > 0 && matches!(t[end - 1], 'u' | 'U' | 'l' | 'L') { end -= 1; }
    let s: String = t[..end].iter().collect();
    if s.len() >= 2 && (s.starts_with("0x") || s.starts_with("0X")) {
        i128::from_str_radix(&s[2..], 16).map_err(|_| ())
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return Err(()); }
        s.parse::<i128>().map_err(|_| ())
    }
}

/// `(base, member, type)`.
type Place = (Text, Text, Option<Text>);

/// `_place(text)`: `Err` is a Python exception.
fn place(text: &[char]) -> Result<Option<Place>, ()> {
    let text = squash(text);
    if let Some(m) = re(&format!(r"(?:M2C_FIELD\(({IDENT}),(\w+)\*,({NUMBER})\))\Z")).match_at(&text, 0) {
        let off = int0(group(&text, &m, 3))?;
        return Ok(Some((group(&text, &m, 1).to_vec(), cs(&off.to_string()), Some(group(&text, &m, 2).to_vec()))));
    }
    if let Some(m) = re(&format!(r"(?:({IDENT})->({IDENT}))\Z")).match_at(&text, 0) {
        return Ok(Some((group(&text, &m, 1).to_vec(), group(&text, &m, 2).to_vec(), None)));
    }
    Ok(None)
}

fn apart(stored: &[char], kept: &[char]) -> Result<bool, ()> {
    let (one, other) = (place(stored)?, place(kept)?);
    Ok(match (one, other) {
        (Some(a), Some(b)) => a.0 == b.0 && a.1 != b.1 && a.2.is_none() == b.2.is_none(),
        _ => false,
    })
}

fn call_re() -> crate::pyre::Regex {
    re(&format!(r"\b(?!(?:M2C_FIELD|sizeof|__typeof__)\b){IDENT}\s*\("))
}

fn barrier_re() -> crate::pyre::Regex {
    re(&format!(r"[{{}}]|\b(?:if|else|for|while|do|switch|case|default|return|goto|break|continue)\b|(?<![?\w]){IDENT}\s*:(?!:)"))
}

fn contains2(t: &[char], a: &str) -> bool {
    super::pattern_repairs::contains(t, a)
}

/// `_site(part, source, decl)`: `Ok(None)` for no site; `Err` where Python raises.
fn site(part: &View, source: &[char], decl: &Decl) -> Result<Option<Vec<Edit>>, ()> {
    let local = decl.name(part);
    let mentions = refs(part, decl);
    let words: Vec<&[char]> = decl.type_(part).split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    let normalized: Text = words.join(&' ');
    if mentions.len() < 3 || !full(WORD, &normalized) { return Ok(None); }
    let clean = &part.clean;
    let first = mentions[0].0;
    if !matches!(rstrip(slice(clean, part.opening, first)).last(), Some(';' | '{' | '}')) { return Ok(None); }
    let l = esc(local);
    let pair_re = re(&format!(r"{local_}\s*=\s*([^;=]+?)\s*([-+])\s*({NUMBER})\s*;\s*([^;={{}}]+?)\s*=\s*{local_}\s*;", local_ = l));
    let Some(pair) = pair_re.match_at(clean, first) else { return Ok(None) };
    let stored_span = span(&pair, 4);
    let place_text = strip(slice(clean, stored_span.0, stored_span.1)).to_vec();
    let pair_end = span(&pair, 0).1;
    if squash(group(clean, &pair, 1)) != squash(&place_text) || call_re().search(&place_text, 0).is_some()
        || contains2(&place_text, "++") || contains2(&place_text, "--")
    {
        return Ok(None);
    }
    let parts = place(&place_text)?;
    if parts.is_none() && !full(IDENT, &place_text) { return Ok(None); }
    if let Some(p) = &parts {
        if let Some(t) = &p.2 {
            if !full(WORD, t) { return Ok(None); }
        }
        let window = slice(clean, pair_end, mentions.last().unwrap().1);
        if re(&format!(r"\b{}\s*=(?!=)", p.0.iter().collect::<String>())).search(window, 0).is_some() { return Ok(None); }
    }
    let reads: Vec<(usize, usize)> = mentions[1..].iter().copied().filter(|h| h.0 >= pair_end).collect();
    if reads.len() != mentions.len() - 2 || reads.is_empty() { return Ok(None); }
    let Some(semi) = (reads.last().unwrap().0..clean.len()).find(|&i| clean[i] == ';') else { return Ok(None) };
    let last_end = semi + 1;
    let run = slice(clean, pair_end, last_end);
    let ternary = sub(&re(r"\?[^;:]*:"), run, &cs("?"));
    if barrier_re().search(&ternary, 0).is_some() || call_re().search(run, 0).is_some() || contains2(run, "++") || contains2(run, "--") {
        return Ok(None);
    }
    let local_names: BTreeSet<Text> = locals_for(part).iter().map(|d| d.name(part).to_vec()).collect();
    let mut statements: Vec<&[char]> = run.split(|&c| c == ';').collect();
    statements.pop();
    let stored_re = rx(&[&cs(&format!(r"\s*(.+?)\s*(?:<<|>>|[-+*/%&|^])?=(?!=)"))], DOTALL);
    let assign_re = re(r"(?<![=!<>])=(?!=)");
    for (index, statement) in statements.iter().enumerate() {
        let Some(stored) = stored_re.match_at(statement, 0) else { return Ok(None) };
        if assign_re.search(slice_from(statement, span(&stored, 0).1), 0).is_some() { return Ok(None); }
        let left = strip(group(statement, &stored, 1));
        if local_names.contains(left) && left != local && left != &place_text[..]
            && parts.as_ref().map_or(true, |p| left != &p.0[..])
        {
            continue;
        }
        if index != statements.len() - 1 && !apart(left, &place_text)? { return Ok(None); }
    }
    if parts.is_none() {
        let joined: Text = statements[..statements.len().saturating_sub(1)].join(&';');
        let pat = format!(r"\*|\bM2C_FIELD\b|->|\[|\b{}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)", place_text.iter().collect::<String>());
        if re(&pat).search(&joined, 0).is_some() { return Ok(None); }
    }
    let written = strip(slice(source, stored_span.0, stored_span.1)).to_vec();
    let mut edits: Vec<Edit> = vec![(first, pair_end, [written.clone(), cs(" "), group(clean, &pair, 2).to_vec(), cs("= "), group(clean, &pair, 3).to_vec(), cs(";")].concat())];
    for hit in &reads { edits.push((hit.0, hit.1, written.clone())); }
    let line_re = re_m(&format!(r"^[ \t]*{}\s*{l}\s*;[ \t]*\n", esc(decl.type_(part))));
    if let Some(m) = line_re.search(slice_from(source, 0), part.opening) {
        let (ls, le) = span(&m, 0);
        if ls <= decl.start && decl.start < le { edits.push((ls, le, vec![])); }
    }
    Ok(Some(edits))
}

/// `variants(source, name)`; `None` where Python would raise.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let _ = blank;
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let mut sites: Vec<(Text, Vec<Edit>)> = vec![];
    for decl in locals_for(&part) {
        let n = decl.name(&part).to_vec();
        if sites.iter().any(|(l, _)| *l == n) { continue; }
        if let Some(edits) = site(&part, source, &decl).ok()? { sites.push((n, edits)); }
    }
    let mut groups: Vec<Vec<&Vec<Edit>>> = vec![];
    if sites.len() > 1 { groups.push(sites.iter().map(|(_, e)| e).collect()); }
    for (_, e) in &sites { groups.push(vec![e]); }
    let mut children: Vec<Text> = vec![];
    for group_ in groups {
        let mut all: Vec<Edit> = group_.iter().flat_map(|e| e.iter().cloned()).collect();
        all.sort();
        all.dedup();
        let child = edit(source, &all);
        if !children.contains(&child) { children.push(child); }
    }
    Some(children.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "field_increment_reread.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
