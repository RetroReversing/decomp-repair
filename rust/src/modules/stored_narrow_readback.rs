//! stored_narrow_readback.py: m2c's shift pair of a value just stored in a halfword, written as the halfword read back.
//! Complete for every argument; `variants` answers `None` (keep the Python) where Python raises: `int(text, 0)` on a
//! constant with a leading zero or beyond 128 bits, or a declaration the second pass finds already deleted.
use super::csource::{blank, find, sl, strip, sub};
use super::pattern_repairs::{close, lstrip, re};
use super::wave3_m_util::{fullmatch, grp, int0, rfind_ch, span};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::{HashMap, HashSet};

type Text = Vec<char>;

const FAMILY: &str = "stored_narrow_readback";
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0x[0-9A-Fa-f]+|\d+)";

fn number(text: &[char]) -> Option<i128> {
    match int0(text) {
        Ok(Some(v)) if v <= i64::MAX as u128 => Some(v as i128),
        _ => None,
    }
}

type Prod = (String, i128);
type Key = (String, Option<i128>);

fn st(t: &[char]) -> String { t.iter().collect() }

/// `_product(text)`: `Ok(None)` is Python's None; `Err(())` where Python raises.
fn product(text: &[char]) -> Result<Option<Prod>, ()> {
    let t = strip(text);
    let Some(m) = fullmatch(&[&cs(&format!(r"({IDENT})\s*(\*|<<)\s*({NUMBER})"))], 0, t) else { return Ok(None) };
    let by = number(grp(t, &m, 3).unwrap()).ok_or(())?;
    let var = st(grp(t, &m, 1).unwrap());
    if st(grp(t, &m, 2).unwrap()) == "<<" {
        return Ok(if by < 16 { Some((var, by)) } else { None });
    }
    if by < 2 || by & (by - 1) != 0 || by > 0x8000 { return Ok(None); }
    Ok(Some((var, (127 - by.leading_zeros()) as i128)))
}

fn field_re() -> Regex {
    re(&format!(r"M2C_FIELD\s*\(\s*&\s*({IDENT})\s*,\s*(s16|u16)\s*\*\s*,\s*({NUMBER})\s*\)"))
}

/// `_place(text, halfwords)`; `Err(())` where Python raises.
fn place(text: &[char], halfwords: &HashMap<String, String>) -> Result<(Option<Key>, Option<String>), ()> {
    let t = strip(text);
    if let Some(m) = fullmatch(&[&cs(&format!(r"M2C_FIELD\s*\(\s*&\s*({IDENT})\s*,\s*(s16|u16)\s*\*\s*,\s*({NUMBER})\s*\)"))], 0, t) {
        let off = number(grp(t, &m, 3).unwrap()).ok_or(())?;
        return Ok((Some((st(grp(t, &m, 1).unwrap()), Some(off))), Some(st(grp(t, &m, 2).unwrap()))));
    }
    if fullmatch(&[&cs(IDENT)], 0, t).is_some() {
        let n = st(t);
        let kind = halfwords.get(&n).cloned();
        return Ok((Some((n, None)), kind));
    }
    Ok((None, None))
}

fn statements(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let region = sl(clean, start, end);
    re(r"[^;{}]*[;{}]").find_all(region).iter().map(|m| {
        let (a, b) = span(m, 0);
        let text = &region[a..b];
        (start + a + text.len() - lstrip(text).len(), start + b)
    }).collect()
}

fn calls(code: &[char]) -> bool {
    let flat = sub(&field_re(), code, &cs("F"));
    re(&format!(r"{IDENT}\s*\(|\(\s*\*[^()]*\)\s*\(")).search(&flat, 0).is_some()
}

struct Row { a: usize, b: usize, new: Text }

fn reads(clean: &[char], opening: usize, end: usize, halfwords: &HashMap<String, String>, local_names: &HashSet<String>) -> Result<Vec<Row>, ()> {
    let mut rows: Vec<Row> = vec![];
    let mut stored: HashMap<Prod, (Key, String, String)> = HashMap::new();
    let mut held: HashMap<String, Prod> = HashMap::new();
    let keyword = re(r"\b(?:if|else|for|while|do|switch|case|goto|return|break|continue)\b|:|\+\+|--");
    let shift = re(&format!(r"(?:\(\s*(?:s32|int)\s*\)\s*)?\(\s*({IDENT})\s*<<\s*({NUMBER})\s*\)\s*>>\s*({NUMBER})(?![\w.])"));
    let assign = rx(&[&cs(r"(.+?)(?<![=!<>+\-*/&|^%])=(?!=)\s*(.+)")], DOTALL);
    let decl = cs(r"(?:s8|u8|s16|u16|s32|u32|int|short|char)\s+\**[A-Za-z_]\w*");
    let declared_re = format!(r"(?:s16|u16|s32|u32|int|short)\s+({IDENT})");
    let ident_full = cs(IDENT);
    let chain = re(r"(?<![=!<>])=(?!=)");
    for (begin, stop) in statements(clean, opening + 1, end.saturating_sub(1)) {
        let code = sl(clean, begin, stop);
        if code.last() != Some(&';') || keyword.search(code, 0).is_some() {
            stored.clear();
            held.clear();
            continue;
        }
        for pair in shift.find_all(code) {
            let up = number(grp(code, &pair, 2).unwrap()).ok_or(())?;
            let down = number(grp(code, &pair, 3).unwrap()).ok_or(())?;
            if let Some(known) = stored.get(&(st(grp(code, &pair, 1).unwrap()), up - 16)) {
                if (16..32).contains(&down) {
                    let read = if known.2 == "s16" { known.1.clone() } else { format!("(s16) {}", known.1) };
                    let amount = down - 16;
                    let (ps, pe) = span(&pair, 0);
                    rows.push(Row { a: begin + ps, b: begin + pe, new: cs(&if amount != 0 { format!("{read} >> {amount}") } else { read }) });
                }
            }
        }
        if calls(code) {
            stored.clear();
            held.clear();
            continue;
        }
        let inner = strip(sl(code, 0, code.len() - 1)).to_vec();
        let found = assign.match_at(&inner, 0).filter(|m| span(m, 0).1 == inner.len());
        // `.fullmatch`: the greedy `(.+)` always reaches the end, so a match from 0 is a full match
        if found.is_none() && fullmatch(&[&decl], 0, &inner).is_some() { continue; }
        let Some(found) = found else { stored.clear(); continue };
        let right_raw = grp(&inner, &found, 2).unwrap();
        if chain.search(right_raw, 0).is_some() { stored.clear(); continue; }
        let left = strip(grp(&inner, &found, 1).unwrap()).to_vec();
        let right = strip(right_raw).to_vec();
        let declared = fullmatch(&[&cs(&declared_re)], 0, &left);
        let name: Text = match &declared { Some(d) => grp(&left, d, 1).unwrap().to_vec(), None => left.clone() };
        let (key, kind) = place(&left, halfwords)?;
        let prod = match product(&right)? { Some(p) => Some(p), None => held.get(&st(&right)).cloned() };
        let name_s = st(&name);
        if fullmatch(&[&ident_full], 0, &name).is_some() && local_names.contains(&name_s) {
            stored.retain(|v, _| v.0 != name_s);
            held.remove(&name_s);
            held.retain(|_, v| v.0 != name_s);
            if let Some(p) = prod { if p.0 != name_s { held.insert(name_s, p); } }
            continue;
        }
        let Some(key) = key else { stored.clear(); continue };
        stored.retain(|_, (other, _, _)| {
            !(*other == key || other.0 == key.0 || (other.0 == key.0 && (key.1.is_none() || other.1.is_none())))
        });
        if let (Some(k), Some(p)) = (kind, prod) {
            stored.entry(p).or_insert((key, st(&left), k));
        }
    }
    Ok(rows)
}

fn locals(text: &[char]) -> Vec<String> {
    rx(&[&cs(&format!(r"^[ \t]*(?:s16|u16|s32|u32|int|short)\s+({IDENT})\s*;[ \t]*\n"))], MULTILINE)
        .find_all(text).iter().map(|m| st(grp(text, m, 1).unwrap())).collect()
}

fn declaration(text: &[char], local: &str) -> Option<(usize, usize)> {
    rx(&[&cs(&format!(r"^[ \t]*(?:s16|u16|s32|u32|int|short)\s+{local}\s*;[ \t]*\n"))], MULTILINE).search(text, 0).map(|m| span(&m, 0))
}

fn apply(text: &[char], edits: &mut Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    edits.reverse();
    let mut s = text.to_vec();
    for (a, b, new) in edits.iter() {
        let a = (*a).min(s.len());
        let tail: Text = if *b >= s.len() { vec![] } else { s[*b..].to_vec() };
        s.truncate(a);
        s.extend(new.iter().copied());
        s.extend(tail);
    }
    s
}

fn through_local(text0: &[char], name: &[char]) -> Result<Text, ()> {
    let mut text = text0.to_vec();
    for local in locals(&text) {
        let sp = find(&text, name).ok_or(())?;
        let clean = blank(&text);
        let region = sl(&clean, sp.0, sp.1).to_vec();
        let word = format!(r"(?<![\w.>]){local}\b");
        let mentions = re(&word).find_all(&region).len();
        let sets = re(&format!(r"{word}\s*=(?!=)\s*((?:\(s16\) )?M2C_FIELD\([^;]*;|(?:\(s16\) )?{IDENT}(?: >> \d+)?;)")).find_all(&region);
        let uses = re(&format!(r"(?<![=!<>])=\s*((?:\(\s*s16\s*\)\s*)?{word})\s*;")).find_all(&region);
        if sets.len() != 1 || uses.is_empty() || mentions != 2 + uses.len() { continue; }
        let (vs, ve) = span(&sets[0], 1);
        if !super::pattern_repairs::contains(&region[vs..ve], ">>") { continue; }
        let value = sl(&text, sp.0 + vs, sp.0 + ve - 1).to_vec();
        let mut edits: Vec<(usize, usize, Text)> = uses.iter().map(|u| { let (a, b) = span(u, 1); (sp.0 + a, sp.0 + b, value.clone()) }).collect();
        let line = rfind_ch(&text, '\n', 0, sp.0 + span(&sets[0], 0).0).map_or(0, |p| p + 1);
        edits.push((line, sp.0 + span(&sets[0], 0).1 + 1, vec![]));
        let (da, db) = declaration(&text, &local).ok_or(())?;
        edits.push((da, db, vec![]));
        text = apply(&text, &mut edits);
    }
    Ok(text)
}

fn inline_products(text0: &[char], name: &[char]) -> Result<Text, ()> {
    let mut text = text0.to_vec();
    for local in locals(&text) {
        let sp = find(&text, name).ok_or(())?;
        let clean = blank(&text);
        let body = sl(&clean, sp.0, sp.1).to_vec();
        let word = format!(r"(?<![\w.>]){local}\b");
        let sets = rx(&[&cs(&format!(r"^[ \t]*{word}\s*=(?!=)\s*([^;]*);[ \t]*\n"))], MULTILINE).find_all(&body);
        if sets.len() != 1 { continue; }
        let value_raw = grp(&body, &sets[0], 1).unwrap().to_vec();
        let Some(prod) = product(&value_raw)? else { continue };
        let uses = re(&format!(r"(?<![=!<>])=\s*({word})\s*;")).find_all(&body);
        if uses.is_empty() || re(&word).find_all(&body).len() != 2 + uses.len() { continue; }
        let after = sl(&body, span(&sets[0], 0).1, body.len());
        if re(&format!(r"(?<![\w.>]){}\s*(?:[+\-*/&|^]|<<|>>)?=(?!=)", prod.0)).search(after, 0).is_some() { continue; }
        let value = strip(&value_raw).to_vec();
        let mut edits: Vec<(usize, usize, Text)> = uses.iter().map(|u| { let (a, b) = span(u, 1); (sp.0 + a, sp.0 + b, value.clone()) }).collect();
        edits.push((sp.0 + span(&sets[0], 0).0, sp.0 + span(&sets[0], 0).1, vec![]));
        let (da, db) = declaration(&text, &local).ok_or(())?;
        edits.push((da, db, vec![]));
        text = apply(&text, &mut edits);
    }
    Ok(text)
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let mut halfwords: HashMap<String, String> = HashMap::new();
    for m in re(&format!(r"\bextern\s+(s16|u16)\s+({IDENT})\s*;")).find_all(&clean) {
        halfwords.insert(st(grp(&clean, &m, 2).unwrap()), st(grp(&clean, &m, 1).unwrap()));
    }
    let body = sl(&clean, opening, end);
    let region = sl(&clean, sp.0, end);
    let local_names: HashSet<String> = re(&format!(r"(?:\b(?:s8|u8|s16|u16|s32|u32|int|short|char)\s+)({IDENT})\s*(?=[;=,)])"))
        .find_all(region).iter().map(|m| st(grp(region, m, 1).unwrap())).collect();
    let has = |n: &str| { let n = cs(n); body.windows(2).any(|w| w == &n[..]) };
    if !has(">>") || !has("<<") { return Some(vec![]); }
    let mut rows = reads(&clean, opening, end, &halfwords, &local_names).ok()?;
    if rows.is_empty() { return Some(vec![]); }
    rows.sort_by(|x, y| (y.a, y.b, &y.new).cmp(&(x.a, x.b, &x.new)));
    let mut plain = source.to_vec();
    for r in &rows {
        let tail = if r.b >= plain.len() { vec![] } else { plain[r.b..].to_vec() };
        plain.truncate(r.a.min(plain.len()));
        plain.extend(r.new.iter().copied());
        plain.extend(tail);
    }
    let through = through_local(&plain, name).ok()?;
    let order = [inline_products(&through, name).ok()?, through, inline_products(&plain, name).ok()?, plain];
    let mut result: Vec<(String, Text)> = vec![];
    for text in order {
        if text != source && !result.iter().any(|(_, seen)| *seen == text) { result.push((FAMILY.to_string(), text)); }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stored_narrow_readback.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
