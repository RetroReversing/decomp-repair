//! stored_field_readback_index.py: an array index the function has just stored into a field, read back from the field
//! instead of repeated. Complete; `variants` answers `ni` where Python raises (a literal beyond 30 digits, a refused
//! statement range or a field offset beyond 128 bits).
use super::arm_block_support::statements;
use super::hand_found_support::{blocks, calls_in, fields, local_type, number, simple, store_target};
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re};
use super::wave3_m_util::{fullmatch, span as gspan, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "stored_field_readback_index";
const MAX_CHILDREN: usize = 8;
const WINDOW: usize = 12;
const LARGEST: i128 = 0xFFFF;

#[derive(Clone, PartialEq, Eq, Debug)]
enum Key {
    Name(Text),
    Off(i128, i128, Text),
}

fn full(p: &str, t: &[char]) -> bool {
    fullmatch(&[&cs(p)], 0, t).is_some()
}

fn is_integer(t: &[char]) -> bool {
    re(r"(?:[su](?:8|16|32)|(?:unsigned|signed)\s+(?:char|short|int)|char|short|int|unsigned)$").match_at(t, 0).is_some()
}

fn lvalue(clean: &[char], start: usize, end: usize) -> Option<Option<(Text, Key)>> {
    let text = strip(&clean[start..end]);
    if let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*->\s*({IDENT})"))], 0, text) {
        return Some(Some((group(text, &m, 1).to_vec(), Key::Name(group(text, &m, 2).to_vec()))));
    }
    let found = fields(clean, start, Some(end)).ok()?;
    if found.len() == 1 && strip(&clean[start..end]) == &clean[found[0].start..found[0].end] && found[0].size.is_some_and(|s| s != 0) {
        let f = &found[0];
        return Some(Some((f.base.clone(), Key::Off(f.offset, f.size.unwrap(), f.kind.clone()))));
    }
    Some(None)
}

fn apart(one: &Key, other: &Key) -> bool {
    match (one, other) {
        (Key::Name(a), Key::Name(b)) => a != b,
        (Key::Off(a, s, _), Key::Off(b, t, _)) => a + s <= *b || b + t <= *a,
        _ => false,
    }
}

fn store(clean: &[char], sp: (usize, usize)) -> Option<(usize, usize, Text)> {
    let text = &clean[sp.0..sp.1];
    let hit = if simple(text) { store_target(text) } else { None }?;
    let at = sp.0 + (0..=text.len().saturating_sub(hit.0.len())).find(|&i| text[i..].starts_with(&hit.0))?;
    Some((at, at + hit.0.len(), strip(&hit.1).to_vec()))
}

/// `Some(None)` where Python answers False for a non-store; `None` where Python raises.
fn harmless(part: &View, sp: (usize, usize), base: &[char], key: &Key, value: &[char]) -> Option<bool> {
    let clean = &part.clean;
    let text = &clean[sp.0..sp.1];
    if !simple(text) || !calls_in(text, &[cs("M2C_FIELD"), cs("sizeof")]).is_empty() || re(r"\+\+|--").search(text, 0).is_some() {
        return Some(false);
    }
    let Some(hit) = store(clean, sp) else {
        return Some(re(r"(?<![=!<>])=(?!=)").search(text, 0).is_none());
    };
    let lv = strip(&clean[hit.0..hit.1]);
    if full(IDENT, lv) {
        return Some(lv != base && lv != value);
    }
    let target = lvalue(clean, hit.0, hit.1)?;
    Some(match target { Some((b, k)) => b == base && apart(&k, key), None => false })
}

fn uses(clean: &[char], sp: (usize, usize), value: &[char], number_value: Option<i128>) -> Option<Vec<(usize, usize)>> {
    let text = &clean[sp.0..sp.1];
    let mut found = vec![];
    match number_value {
        None => {
            let v: String = escape(value).iter().collect();
            for m in re(&format!(r"\[\s*({v})\s*\]")).find_all(text) {
                let (a, b) = gspan(&m, 1);
                found.push((sp.0 + a, sp.0 + b));
            }
        }
        Some(n) => {
            for m in re(&format!(r"\[\s*({NUMBER})\s*\]")).find_all(text) {
                if number(group(text, &m, 1)).ok()? == n {
                    let (a, b) = gspan(&m, 1);
                    found.push((sp.0 + a, sp.0 + b));
                }
            }
            for m in re(&format!(r"\(\s*({NUMBER})\s*\*\s*{NUMBER}\s*\)")).find_all(text) {
                if number(group(text, &m, 1)).ok()? == n {
                    let (a, b) = gspan(&m, 1);
                    found.push((sp.0 + a, sp.0 + b));
                }
            }
        }
    }
    let _ = finditer;
    Some(found)
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mut out: Vec<Text> = vec![];
    for (lo, hi) in blocks(&part)? {
        let spans = statements(clean, lo as isize, hi as isize)?;
        for (k, &sp) in spans.iter().enumerate() {
            let Some(hit) = store(clean, sp) else { continue };
            if !calls_in(&clean[sp.0..sp.1], &[cs("M2C_FIELD"), cs("sizeof")]).is_empty() { continue; }
            let Some((base, key)) = lvalue(clean, hit.0, hit.1)? else { continue };
            let value = hit.2.clone();
            if let Key::Off(_, _, kind) = &key {
                let mut k2 = kind.clone();
                if k2.last() == Some(&'*') {
                    k2.pop();
                    while k2.last().is_some_and(|&c| crate::scan::py_isspace(c)) { k2.pop(); }
                }
                if !is_integer(strip(&k2)) { continue; }
            }
            let constant = if full(NUMBER, &value) { Some(number(&value).ok()?) } else { None };
            if constant.is_none() {
                let ok = full(IDENT, &value) && local_type(&part, &value).is_some_and(|t| !t.is_empty() && is_integer(&t));
                if !ok { continue; }
            }
            if let Some(c) = constant {
                if !(0..=LARGEST).contains(&c) { continue; }
            }
            let lvalue_text = strip(&clean[hit.0..hit.1]).to_vec();
            let mut found: Vec<Vec<(usize, usize)>> = vec![];
            let hv: Text = if constant.is_none() { value.clone() } else { vec![] };
            for &later in spans.iter().skip(k + 1).take(WINDOW) {
                let u = uses(clean, later, &value, constant)?;
                let h = harmless(&part, later, &base, &key, &hv)?;
                if !u.is_empty() && h { found.push(u); }
                if !h { break; }
            }
            for u in found.iter().take(MAX_CHILDREN) {
                let edits: Vec<_> = u.iter().map(|&(a, b)| (a, b, lvalue_text.clone())).collect();
                out.push(edit(source, &edits));
            }
            if found.len() > 1 {
                let edits: Vec<_> = found.iter().flatten().map(|&(a, b)| (a, b, lvalue_text.clone())).collect();
                out.push(edit(source, &edits));
            }
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) { uniq.push(t); }
    }
    uniq.truncate(MAX_CHILDREN);
    Some(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_field_readback_index.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
