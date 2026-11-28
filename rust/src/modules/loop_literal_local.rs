//! loop_literal_local.py: a literal a call-free loop stores, held in a local set above the loop's own initialisations.
//! A literal the Python's `int(x, 0)` rejects (leading zeros) or that does not fit 127 bits: `variants` returns `None`
//! ("keep the Python").
use super::csource::{blank, find};
use super::integer_repair_support::{edit, IDENT};
use super::loop_address_hoist_repairs::loops_of;
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span};
use super::wave3_m_util::{fullmatch, int0};
use super::{cs, rx};
use crate::pyre::MULTILINE;

const FAMILY: &str = "loop_literal_local";
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";
const LIMIT: usize = 4;

type Text = Vec<char>;

/// `int(lit, 0)` for the literals `LITERAL` matches; `None` when Python raises or the value is too large.
fn value(lit: &[char]) -> Option<i128> {
    let (neg, digits) = match lit.first() {
        Some('-') => (true, &lit[1..]),
        _ => (false, lit),
    };
    let v = int0(digits).ok()??;
    let v = i128::try_from(v).ok()?;
    Some(if neg { -v } else { v })
}

/// `variants(source, name)`: `(family, text)` pairs, or `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let Some((s0, s1)) = find(source, name) else { return Some(result) };
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + s0) else { return Some(result) };
    let end = close(&clean, opening, '{', '}').unwrap_or(s1);
    if re(r"(?m)\b(?:asm|__asm__)\b|^\s*#").search(slice(&clean, opening, end), 0).is_some() {
        return Some(result);
    }
    let store_re = re(&format!(r"(\*[^;{{}}=]+?)=(?!=)\s*({LITERAL})\s*;"));
    let call = re(&format!(r"\b(?!(?:if|while|for|switch|return|sizeof|do|else)\b){IDENT}\s*\("));
    let simple = [cs(&format!(
        r"[ \t]*{IDENT}\s*=(?!=)\s*[^;{{}}()]*(?:\([^;{{}}]*\)[^;{{}}()]*)*;[ \t]*\n"
    ))];
    let decl_re = re(&format!(r"(?m)^([ \t]*)(?:s32|int|long)[ \t]+{IDENT}[ \t]*;[ \t]*\n"));
    for lp in loops_of(&clean, opening, end) {
        let text = slice(&clean, lp.0, lp.1);
        if !text.starts_with(&['d', 'o']) || call.search(slice_from(text, 2), 0).is_some() {
            continue;
        }
        let mut stores = vec![];
        for m in store_re.find_all(text) {
            if value(group(text, &m, 2))? != 0 {
                stores.push(m);
            }
        }
        let mut literals: Vec<&[char]> = stores.iter().map(|m| group(text, m, 2)).collect();
        literals.sort();
        literals.dedup();
        if stores.len() != 1 || literals.len() != 1 {
            continue;
        }
        let store = &stores[0];
        let lit = group(text, store, 2).to_vec();
        let line = source[..lp.0].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if !slice(source, line, lp.0).iter().all(|&c| crate::scan::py_isspace(c)) {
            continue;
        }
        // one to three plain assignment statements, one per line, right above the loop
        let (mut starts, mut at) = (vec![], line);
        for _ in 0..3 {
            if at == 0 {
                break;
            }
            let previous = source[..at - 1].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if fullmatch(&[&simple[0]], 0, slice(&clean, previous, at)).is_none() {
                break;
            }
            starts.push(previous);
            at = previous;
        }
        if starts.is_empty() {
            continue;
        }
        let first = *starts.last().unwrap();
        let indent_len = source[first..].iter().position(|&c| c != ' ' && c != '\t').unwrap_or(source.len() - first);
        let indent = &source[first..first + indent_len];
        let v = value(&lit)?;
        let local: Text = cs(&if v >= 0 { format!("lit_{:X}", v.abs()) } else { format!("neg_{:X}", v.abs()) });
        if rx(&[&cs(r"\b"), &local, &cs(r"\b")], 0).search(source, 0).is_some() {
            continue;
        }
        let Some(decl) = decl_re.search(slice(source, opening, end), 0) else { continue };
        let at_decl = opening + decl[1].unwrap();
        let lit_at = lp.0 + span(store, 2).0;
        let cat = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
        let setter = cat(&[indent, &local, &cs(" = "), &lit, &cs(";\n")]);
        let decl_text = cat(&[&source[opening + decl[2].unwrap()..opening + decl[3].unwrap()], &cs("s32 "), &local, &cs(";\n")]);
        let edits = vec![(first, first, setter.clone()), (lit_at, lit_at + lit.len(), local.clone()), (at_decl, at_decl, decl_text.clone())];
        result.push((FAMILY.into(), edit(source, &edits)));
        if starts.len() >= 2 {
            let (a, b) = (starts[1], starts[0]);
            let swapped_text = cat(&[slice(source, b, line), slice(source, a, b)]);
            let swapped = vec![(first, first, setter), (a, line, swapped_text), (lit_at, lit_at + lit.len(), local.clone()), (at_decl, at_decl, decl_text)];
            result.push((FAMILY.into(), edit(source, &swapped)));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_literal_local.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
