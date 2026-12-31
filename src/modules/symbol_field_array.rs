//! symbol_field_array.py: a table m2c stores through its symbol's address, field by field, declared as the array it is.
//!
//! Python raises (`int('007', 0)`, a decimal literal with leading zeros) when an offset is written that way and the
//! symbol's accesses share one element type: `variants` returns `None` ("keep the Python") for exactly those inputs, and
//! for offsets that overflow 64 bits.
use super::pattern_repairs::re;
use super::csource::{blank, find, strip, sub};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "symbol_field_array";
const LIMIT: usize = 8;
const MINIMUM: usize = 3;
const IDENT: &str = r"[A-Za-z_]\w*";

fn cat(parts: &[&[char]]) -> Vec<char> { parts.iter().flat_map(|p| p.iter().copied()).collect() }

fn size_of(element: &[char]) -> Option<i64> {
    if element.last() == Some(&'*') { return Some(4); }
    let last = element.split(|c| py_isspace(*c)).filter(|p| !p.is_empty()).last()?;
    let last: String = last.iter().collect();
    Some(match last.as_str() {
        "s8" | "u8" | "char" | "M2C_UNK8" => 1,
        "s16" | "u16" | "short" | "M2C_UNK16" => 2,
        "s32" | "u32" | "int" | "long" | "f32" | "float" | "M2C_UNK" | "M2C_UNK32" => 4,
        "s64" | "u64" | "f64" | "double" => 8,
        _ => return None,
    })
}

/// `int(text, 0)` for the digits the field pattern allows: `None` where Python raises or the value does not fit.
fn int0(t: &[char]) -> Option<i64> {
    let s: String = t.iter().collect();
    if s.starts_with("0x") || s.starts_with("0X") {
        i64::from_str_radix(&s[2..], 16).ok()
    } else {
        if s.len() > 1 && s.starts_with('0') && s.chars().any(|c| c != '0') { return None; }
        s.parse::<i64>().ok()
    }
}

struct Table {
    element: Vec<char>,
    size: i64,
    decl: (usize, usize),
    accesses: Vec<(usize, usize, i64)>,
}

/// `Err(())`: Python would raise.
fn tables(clean: &[char], span: (usize, usize)) -> Result<Vec<(Vec<char>, Table)>, ()> {
    let field = rx(&[&cs(&format!(
        r"\bM2C_FIELD\s*\(\s*&\s*({IDENT})\s*,\s*({IDENT}(?:\s+{IDENT})?[\s*]*?)\s*\*\s*,\s*(0[xX][0-9a-fA-F]+|\d+)\s*\)"
    ))], 0);
    let cut = &clean[..span.1];
    let mut hits: Vec<(Vec<char>, Vec<Vec<Option<usize>>>)> = vec![];
    let (mut p, mut adv) = (span.0, false);
    while let Some(m) = field.search_from(cut, p, adv) {
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        adv = e == s;
        p = e;
        let sym = clean[m[2].unwrap()..m[3].unwrap()].to_vec();
        match hits.iter_mut().find(|(k, _)| *k == sym) {
            Some(h) => h.1.push(m),
            None => hits.push((sym, vec![m])),
        }
    }
    let star = rx(&[&cs(r"\s*\*")], 0);
    let mut found = vec![];
    for (symbol, accesses) in hits {
        let mut elements: BTreeSet<Vec<char>> = BTreeSet::new();
        for a in &accesses {
            let raw = &clean[a[4].unwrap()..a[5].unwrap()];
            let words: Vec<&[char]> = raw.split(|c| py_isspace(*c)).filter(|p| !p.is_empty()).collect();
            let norm: Vec<char> = words.join(&' ');
            let mut t = sub(&star, &norm, &cs(" *"));
            let mut i = 0;
            let mut out = vec![];
            while i < t.len() {
                if i + 2 < t.len() + 0 && t[i] == '*' && t[i + 1] == ' ' && t[i + 2] == '*' { out.push('*'); out.push('*'); i += 3; } else { out.push(t[i]); i += 1; }
            }
            t = out;
            elements.insert(t);
        }
        if elements.len() != 1 { continue; }
        let element = elements.into_iter().next().unwrap();
        let size = size_of(&element);
        let mut offsets = BTreeSet::new();
        let mut parsed = vec![];
        for a in &accesses {
            let k = int0(&clean[a[6].unwrap()..a[7].unwrap()]).ok_or(())?;
            offsets.insert(k);
            parsed.push((a[0].unwrap(), a[1].unwrap(), k));
        }
        let Some(size) = size else { continue };
        if offsets.len() < MINIMUM || offsets.iter().any(|k| k % size != 0) { continue; }
        let decl_re = rx(&[&cs(&format!(r"^[ \t]*extern\s+({IDENT}[\s*]*?)\b")), &escape(&symbol), &cs(r"\s*;(?:[ \t]*/\*[^\n]*?\*/)?")], MULTILINE);
        let Some(d) = decl_re.search(clean, 0) else { continue };
        let decl = (d[0].unwrap(), d[1].unwrap());
        let use_re = rx(&[&cs(r"\b"), &escape(&symbol), &cs(r"\b")], 0);
        let bad = use_re.find_all(clean).iter().any(|m| {
            let s = m[0].unwrap();
            if decl.0 <= s && s < decl.1 { return false; }
            let before = &clean[..s];
            let mut e = before.len();
            while e > 0 && py_isspace(before[e - 1]) { e -= 1; }
            let amp = e > 0 && before[e - 1] == '&';
            let cast = amp && re(r"\*\s*\)\s*\Z").search(&before[..e - 1], 0).is_some();
            let next = if cast { r"\s*(?:\.|->|\[)" } else { r"\s*(?:\.|->|\[|\+|-)" };
            !amp || rx(&[&cs(next)], 0).match_at(clean, m[1].unwrap()).is_some()
        });
        if bad { continue; }
        found.push((symbol, Table { element, size, decl, accesses: parsed }));
    }
    Ok(found)
}

fn apply(source: &[char], tabs: &[&(Vec<char>, Table)]) -> Vec<char> {
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
    for (symbol, t) in tabs {
        let space: &str = if t.element.last() == Some(&'*') { "" } else { " " };
        let lead = source[t.decl.0..].iter().take_while(|c| py_isspace(**c)).count();
        let start = t.decl.0 + lead;
        let end = (start..source.len()).find(|&i| source[i] == ';').unwrap() + 1;
        edits.push((start, end, cat(&[&cs("extern "), &t.element, &cs(space), symbol, &cs("[];")])));
        for (a, b, k) in &t.accesses {
            edits.push((*a, *b, cat(&[symbol, &cs(&format!("[{}]", k / t.size))])));
        }
    }
    edits.sort_by(|a, b| b.cmp(a));
    let mut out = source.to_vec();
    for (s, e, t) in edits {
        out = cat(&[&out[..s], &t, &out[e..]]);
    }
    out
}

/// `variants(source, name)`; `None` when Python would raise on an offset it cannot read with `int(.., 0)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Vec<char>)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let tabs = tables(&blank(source), span).ok()?;
    let mut order: Vec<&(Vec<char>, Table)> = tabs.iter().collect();
    order.sort_by_key(|(_, t)| std::cmp::Reverse(t.accesses.len()));
    order.truncate(LIMIT);
    let mut groups: Vec<Vec<&(Vec<char>, Table)>> = order.iter().map(|t| vec![*t]).collect();
    if order.len() > 1 { groups.insert(0, order.clone()); }
    Some(groups.iter().map(|g| (FAMILY.to_string(), apply(source, g))).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_field_array.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_symbol_stepped_from_its_address_is_not_made_an_array() {
        let src = |more: &str| format!("extern M2C_UNK D_1;\nvoid f(void) {{\n    M2C_FIELD(&D_1, s32 *, 0) = 1;\n    M2C_FIELD(&D_1, s32 *, 4) = 2;\n    M2C_FIELD(&D_1, s32 *, 8) = 3;\n    M2C_FIELD(&D_1, s32 *, 0xC) = 4;\n{more}}}\n");
        let made = |more: &str| variants(&cs(&src(more)), &cs("f")).unwrap().len();
        assert_eq!(made("    g((&D_1 + 0x48));\n"), 0);
        assert!(made("    g(&D_1);\n") > 0);
        assert!(made("    g((s8 *)&D_1 + 0x48);\n") > 0);
    }
}
