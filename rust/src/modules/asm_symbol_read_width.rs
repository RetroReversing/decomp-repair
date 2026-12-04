//! asm_symbol_read_width.py: reads of a table symbol written at the width and signedness the target loads it with.
//!
//! Domain: `variants` answers `ni` where Python raises (a decimal offset with a leading zero in `%lo(SYM+08)` or in a
//! `(s8 *)&SYM + 08` read, an offset over 128 bits, or an unbalanced `*(T *)(` read inside an address expression).
use super::csource::{blank, find, sl, splitlines};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::BTreeMap;

const LIMIT: usize = 8;
const INTEGER: &str = r"(?:[su](?:8|16|32)|int|short|char|unsigned\s+(?:int|short|char))";
const ID: &str = r"[A-Za-z_]\w*";

type Edit = (usize, usize, Vec<char>);
type Text = Vec<char>;

fn ty(op: &[char]) -> Text {
    cs(match op.iter().collect::<String>().as_str() { "lb" => "s8", "lbu" => "u8", "lh" => "s16", "lhu" => "u16", _ => "s32" })
}

/// `{key: set of ops}` kept in a BTreeMap; the callers keep only the keys with exactly one op.
fn add<K: Ord>(m: &mut BTreeMap<K, Vec<Text>>, k: K, op: Text) {
    let v = m.entry(k).or_default();
    if !v.contains(&op) { v.push(op); }
}

fn widths(asm: &[char]) -> BTreeMap<Text, Text> {
    let re = rx(&[&cs(&format!(r"\b(lbu|lb|lhu|lh|lw)\s+\$\w+\s*,\s*%lo\(\s*({ID})\s*\)"))], 0);
    let mut found = BTreeMap::new();
    for m in re.find_all(asm) { add(&mut found, grp(asm, &m, 2).unwrap().to_vec(), grp(asm, &m, 1).unwrap().to_vec()); }
    found.into_iter().filter(|(_, o)| o.len() == 1).map(|(k, o)| (k, ty(&o[0]))).collect()
}

fn identity_helpers(source: &[char]) -> Vec<Text> {
    let mut out: Vec<Text> = vec![];
    for lead in [r"\bstatic\s+(?:inline\s+)?", r"\binline\s+static\s+"] {
        let re = rx(&[&cs(&format!(r"{lead}[\w ]+?\b({ID})\s*\(\s*[\w ]+?\b({ID})\s*\)\s*\{{\s*return\s+\2\s*;\s*\}}"))], 0);
        for m in re.find_all(source) {
            let g = grp(source, &m, 1).unwrap().to_vec();
            if !out.contains(&g) { out.push(g); }
        }
    }
    out
}

/// A `(` ... `)` span from `start`: `_closing`.
pub fn closing(text: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in start..text.len() {
        depth += (text[i] == '(') as i64 - (text[i] == ')') as i64;
        if depth == 0 { return Some(i + 1); }
    }
    None
}

fn edits_for(source: &[char], name: &[char], sym: &[char], kind: &[char], helpers: &[Text]) -> Vec<Edit> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut edits = vec![];
    let read = rx(&[&cs(&format!(r"\*\s*\(\s*\(\s*(?P<t>{INTEGER})\s*\*\s*\)\s*\(\s*")), &escape(sym), &cs(r"\s*\+")], 0);
    for hit in finditer(&read, &clean, span.0, span.1) {
        let start = hit[0].unwrap();
        let (ts, te) = span_g(&hit, 1);
        let first = start + clean[start..].iter().position(|&c| c == '(').unwrap();
        let mut depth = 0i64;
        let mut end = None;
        for i in first..clean.len() {
            depth += (clean[i] == '(') as i64 - (clean[i] == ')') as i64;
            if depth == 0 { end = Some(i + 1); break; }
        }
        let Some(end) = end else { continue };
        let text = &source[start..end];
        let new = join(&[&text[..ts - start], kind, &text[te - start..]]);
        let mut wrap = None;
        for helper in helpers {
            let before = rx(&[&cs(r"\b"), &escape(helper), &cs(r"\s*\(\s*$")], 0).search(&clean[..start], 0);
            let after = rx(&[&cs(r"\s*\)")], 0).match_at(&clean[end..], 0);
            if let (Some(b), Some(a)) = (before, after) { wrap = Some((b[0].unwrap(), end + a[1].unwrap())); }
        }
        if let Some(w) = wrap { edits.push((w.0, w.1, new)); } else if &clean[ts..te] != kind { edits.push((start, end, new)); }
    }
    edits
}

fn span_g(c: &Caps, n: usize) -> (usize, usize) { (c[2 * n].unwrap(), c[2 * n + 1].unwrap()) }

/// `int(s, 0)` of an offset the patterns admit; `Err` when Python raises or the value exceeds 128 bits.
fn offset(s: &[char]) -> Result<u128, ()> { match int0(s) { Ok(Some(v)) => Ok(v), _ => Err(()) } }

fn offset_widths(asm: &[char]) -> Result<BTreeMap<(Text, u128), Text>, ()> {
    let re = rx(&[&cs(&format!(r"\b(lbu|lb|lhu|lh|lw)\s+\$\w+\s*,\s*%lo\(\s*({ID})\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"))], 0);
    let mut found = BTreeMap::new();
    for m in re.find_all(asm) {
        add(&mut found, (grp(asm, &m, 2).unwrap().to_vec(), offset(grp(asm, &m, 3).unwrap())?), grp(asm, &m, 1).unwrap().to_vec());
    }
    Ok(found.into_iter().filter(|(_, o)| o.len() == 1).map(|(k, o)| (k, ty(&o[0]))).collect())
}

fn offset_edits(source: &[char], name: &[char], widths: &BTreeMap<(Text, u128), Text>) -> Result<BTreeMap<(Text, u128), Vec<Edit>>, ()> {
    let Some(span) = find(source, name) else { return Ok(BTreeMap::new()) };
    let clean = blank(source);
    let read = rx(&[&cs(&format!(
        r"\*\s*(?:\(\s*(?P<outer>\w+)\s*\*\s*\)\s*)?\(\s*(?:\(\s*(?P<inner>\w+)\s*\*\s*\)\s*\(\s*)?\(\s*(?:s8|u8|char)\s*\*\s*\)\s*&\s*(?P<sym>{ID})\s*\+\s*(?P<off>0x[0-9A-Fa-f]+|\d+)\b"))], 0);
    let mut found: BTreeMap<(Text, u128), Vec<Edit>> = BTreeMap::new();
    for hit in finditer(&read, &clean, span.0, span.1) {
        let key = (grp(&clean, &hit, 3).unwrap().to_vec(), offset(grp(&clean, &hit, 4).unwrap())?);
        let Some(kind) = widths.get(&key) else { continue };
        let g = if grp(&clean, &hit, 1).is_some_and(|x| !x.is_empty()) { 1 } else { 2 };
        let Some(cur) = grp(&clean, &hit, g) else { continue };
        if cur.is_empty() || cur == kind.as_slice() { continue; }
        let (gs, ge) = span_g(&hit, g);
        let edit: Vec<Edit> = if cur == cs("f32").as_slice() || cur == cs("float").as_slice() {
            vec![(hit[0].unwrap(), hit[0].unwrap(), cs("(f32) ")), (gs, ge, kind.clone())]
        } else if cur == cs("M2C_UNK").as_slice() || fullmatch(&[&cs(INTEGER)], 0, cur).is_some() {
            vec![(gs, ge, kind.clone())]
        } else { continue };
        found.entry(key).or_default().extend(edit);
    }
    Ok(found)
}

fn strip_comments(line: &[char]) -> Text {
    sub(&rx(&[&cs(r"/\*.*?\*/")], 0), &[], line, 0)
}

struct Held(Vec<(Text, Text)>);
impl Held {
    fn get(&self, r: &[char]) -> Option<Text> { self.0.iter().find(|(k, _)| k == r).map(|x| x.1.clone()) }
    fn pop(&mut self, r: &[char]) { self.0.retain(|(k, _)| k != r); }
    fn set(&mut self, r: &[char], v: Text) { self.pop(r); self.0.push((r.to_vec(), v)); }
}

struct AsmRes { load: Regex, made: Regex, added: Regex, written: Regex, direct: Regex }
fn asm_res() -> AsmRes {
    AsmRes {
        load: rx(&[&cs(r"(lbu|lb|lhu|lh|lw)\s+(\$\w+)\s*,\s*(.*)\((\$\w+)\)")], 0),
        made: rx(&[&cs(&format!(r"addiu\s+(\$\w+)\s*,\s*\$\w+\s*,\s*%lo\(\s*({ID})\s*\)"))], 0),
        added: rx(&[&cs(r"addu\s+(\$\w+)\s*,\s*(\$\w+)\s*,\s*(\$\w+)")], 0),
        written: rx(&[&cs(r"(?!s[bhw]\b|b|j)[a-z][\w.]*\s+(\$\w+)\s*,")], 0),
        direct: rx(&[&cs(&format!(r"%lo\(\s*({ID})\s*\)"))], 0),
    }
}

/// `_address_widths` (`table_mode` false) and `_table_widths` (`table_mode` true).
pub fn register_widths(asm: &[char], table_mode: bool) -> BTreeMap<Text, Text> {
    let r = asm_res();
    let (mut found, mut held): (BTreeMap<Text, Vec<Text>>, Held) = (BTreeMap::new(), Held(vec![]));
    for line in splitlines(asm) {
        let text = strip_comments(line);
        let text = strip(&text);
        let step_made = |held: &mut Held| -> bool {
            if let Some(m) = r.made.match_at(text, 0) { held.set(grp(text, &m, 1).unwrap(), grp(text, &m, 2).unwrap().to_vec()); true } else { false }
        };
        let step_added = |held: &mut Held| -> bool {
            if let Some(m) = r.added.match_at(text, 0) {
                let sym = held.get(grp(text, &m, 2).unwrap()).or_else(|| held.get(grp(text, &m, 3).unwrap()));
                let d = grp(text, &m, 1).unwrap();
                held.pop(d);
                if let Some(s) = sym { held.set(d, s); }
                true
            } else { false }
        };
        if !table_mode {
            if let Some(load) = r.load.match_at(text, 0) {
                let off = strip(grp(text, &load, 3).unwrap());
                let sym = match fullmatch(&[&cs(r"%lo\(\s*([A-Za-z_]\w*)\s*\)")], 0, off) {
                    Some(d) => Some(grp(off, &d, 1).unwrap().to_vec()),
                    None => held.get(grp(text, &load, 4).unwrap()),
                };
                if let Some(s) = sym { add(&mut found, s, grp(text, &load, 1).unwrap().to_vec()); }
                held.pop(grp(text, &load, 2).unwrap());
                continue;
            }
            if step_made(&mut held) || step_added(&mut held) { continue; }
        } else {
            if step_made(&mut held) || step_added(&mut held) { continue; }
            if let Some(load) = r.load.match_at(text, 0) {
                if let Some(s) = held.get(grp(text, &load, 4).unwrap()) { add(&mut found, s, grp(text, &load, 1).unwrap().to_vec()); }
            }
        }
        if let Some(w) = r.written.match_at(text, 0) { held.pop(grp(text, &w, 1).unwrap()); }
    }
    found.into_iter().filter(|(_, ops)| {
        if table_mode { ops.len() == 1 && (ops[0] == cs("lb") || ops[0] == cs("lbu")) } else { ops.len() == 1 }
    }).map(|(k, o)| (k, ty(&o[0]))).collect()
}

/// `_without_nested_reads`; `Err`: Python raises.
pub fn without_nested_reads(text: &[char]) -> Result<Text, ()> {
    let re = rx(&[&cs(r"\*\s*\(\s*\(?\s*\w+\s*\*+\s*\)|\bM2C_FIELD\s*(?=\()")], 0);
    let cast = rx(&[&cs(r"\(\s*\w+\s*\*+\s*\)")], 0);
    let ws_open = rx(&[&cs(r"\s*\(")], 0);
    let mut text = text.to_vec();
    loop {
        let Some(hit) = re.search(&text, 0) else { return Ok(text) };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let end;
        if text[hs] == '*' {
            let start = hs + text[hs..].iter().position(|&c| c == '(').unwrap();
            if cast.match_at(&text[start..], 0).is_none() {
                end = closing(&text, start);
            } else {
                let after = closing(&text, start).ok_or(())?;
                end = match ws_open.match_at(&text, after) { Some(o) => closing(&text, o[1].unwrap() - 1), None => Some(after) };
            }
        } else {
            end = closing(&text, he + text[he..].iter().position(|&c| c == '(').unwrap());
        }
        match end {
            None => return Ok(text[..hs].to_vec()),
            Some(e) => text = join(&[&text[..hs], &cs(" "), &text[e..]]),
        }
    }
}

fn address_edits(source: &[char], name: &[char], widths: &BTreeMap<Text, Text>) -> Result<BTreeMap<Text, Vec<Edit>>, ()> {
    let Some(span) = find(source, name) else { return Ok(BTreeMap::new()) };
    let clean = blank(source);
    let mut found: BTreeMap<Text, Vec<Edit>> = BTreeMap::new();
    let read = rx(&[&cs(r"\*\s*(?:\(\s*)?\(\s*(?P<t>s32|u32|int|M2C_UNK)\s*\*\s*\)\s*(?=\()")], 0);
    for hit in finditer(&read, &clean, span.0, span.1) {
        let Some(end) = closing(&clean, hit[1].unwrap()) else { continue };
        let address = without_nested_reads(&clean[hit[1].unwrap()..end])?;
        let named: Vec<&Text> = widths.keys().filter(|sym| rx(&[&cs(r"(?<![\w.>])"), &escape(sym), &cs(r"\b")], 0).search(&address, 0).is_some()).collect();
        if named.len() == 1 && widths[named[0]] != cs("s32") {
            let (a, b) = span_g(&hit, 1);
            found.entry(named[0].clone()).or_default().push((a, b, widths[named[0]].clone()));
        }
    }
    Ok(found)
}

/// `_index_of(address, sym)`: span of the other term of `index + sym` / `sym + index`.
fn index_of(address: &[char], sym: &[char]) -> Option<(usize, usize)> {
    let name = escape(sym);
    let last = fullmatch(&[&cs(r"\s*(?P<index>.+?)\s*\+\s*"), &name, &cs(r"\s*")], DOTALL, address);
    let hit = match &last { Some(l) => Some(l.clone()), None => fullmatch(&[&cs(r"\s*"), &name, &cs(r"\s*\+\s*(?P<index>.+?)\s*")], DOTALL, address) };
    let hit = hit?;
    let (a, b) = span_g(&hit, 1);
    let index = &address[a..b];
    if rx(&[&cs(r"\b"), &name, &cs(r"\b")], 0).search(index, 0).is_some() { return None; }
    let mut top = index.to_vec();
    let inner_re = rx(&[&cs(r"\([^()]*\)|\[[^\[\]]*\]")], 0);
    loop {
        let inner = sub(&inner_re, &cs("_"), &top, 0);
        if inner == top { break; }
        top = inner;
    }
    let allowed = if last.is_some() { r"[\w\s.*+\-]+" } else { r"[\w\s.*+]+" };
    if fullmatch(&[&cs(allowed)], 0, &top).is_none() { return None; }
    Some((a, b))
}

fn index_edits(source: &[char], name: &[char], widths: &BTreeMap<Text, Text>) -> BTreeMap<Text, Vec<Edit>> {
    let Some(span) = find(source, name) else { return BTreeMap::new() };
    let clean = blank(source);
    let mut found = BTreeMap::new();
    let read = rx(&[&cs(&format!(r"\*\s*\(\s*(?:{INTEGER}|M2C_UNK8?)\s*\*\s*\)\s*(?=\()"))], 0);
    for (sym, kind) in widths {
        let esc = escape(sym);
        let decl = rx(&[&cs(r"\bextern\s+(?P<t>char|s8|u8)\s+"), &esc, &cs(r"\s*\[\s*\]\s*;")], 0).search(&clean, 0);
        let unknown = if decl.is_some() {
            None
        } else {
            rx(&[&cs(r"\bextern\s+(?P<t>M2C_UNK8?|M2C_UNK32|s32)\s+(?P<name>"), &esc, &cs(r")\s*;")], 0).search(&clean, 0)
        };
        if decl.is_none() && unknown.is_none() { continue; }
        let addr_re = rx(&[&cs(r"(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?&\s*"), &esc, &cs(r"\b")], 0);
        let mut edits: Vec<Edit> = vec![];
        for hit in finditer(&read, &clean, span.0, span.1) {
            let he = hit[1].unwrap();
            let Some(end) = closing(&clean, he) else { continue };
            let body = sl(&clean, he + 1, end.wrapping_sub(1));
            let offset_src = sl(source, he + 1, end.wrapping_sub(1));
            let plain: Text = if unknown.is_some() {
                let Some(taken) = addr_re.search(body, 0) else { continue };
                let (ts, te) = (taken[0].unwrap(), taken[1].unwrap());
                let width = te - ts;
                let mut padded: Text = vec![' '; width.saturating_sub(sym.len())];
                padded.extend_from_slice(sym);
                join(&[&body[..ts], &padded, &body[te..]])
            } else {
                body.to_vec()
            };
            if let Some(at) = index_of(&plain, sym) {
                let index = &offset_src[at.0..at.1];
                edits.push((hit[0].unwrap(), end, join(&[sym, &cs("["), index, &cs("]")])));
            }
        }
        if !edits.is_empty() {
            if let Some(unk) = unknown {
                let use_re = rx(&[&cs(r"(?<![\w.>])"), &esc, &cs(r"(?!\w)")], 0);
                let unk_name_start = span_g(&unk, 2).0;
                let window = &clean[span.0..span.1];
                let ok = use_re.find_all(window).iter().all(|m| {
                    let pos = span.0 + m[0].unwrap();
                    pos == unk_name_start || edits.iter().any(|&(a, b, _)| a <= pos && pos < b)
                });
                if ok {
                    edits.push((span_g(&unk, 1).0, unk[1].unwrap(), join(&[kind, &cs(" "), sym, &cs("[];")])));
                    found.insert(sym.clone(), edits);
                }
            } else if let Some(decl) = decl {
                let (a, b) = span_g(&decl, 1);
                if &clean[a..b] != kind.as_slice() { edits.push((a, b, kind.clone())); }
                found.insert(sym.clone(), edits);
            }
        }
    }
    found
}

fn aliases(body: &[char], sym: &[char]) -> Vec<Text> {
    let mut found = vec![];
    let decl = rx(&[&cs(&format!(r"^[ \t]*(?:char|s8|u8)\s*\*\s*(?P<p>{ID})\s*;"))], MULTILINE);
    for d in decl.find_all(body) {
        let p = grp(body, &d, 1).unwrap();
        let w = rx(&[&cs(r"(?<![\w.>*])\b"), &escape(p), &cs(r"\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;]*);")], 0);
        let writes: Vec<&[char]> = w.find_all(body).iter().map(|c| grp(body, c, 1).unwrap()).collect();
        let bad = rx(&[&cs(r"(?:\+\+|--)\s*"), &escape(p), &cs(r"\b|\b"), &escape(p), &cs(r"\s*(?:\+\+|--)|[(,=]\s*&\s*"), &escape(p), &cs(r"\b")], 0);
        if !writes.is_empty() && writes.iter().all(|v| strip(v) == sym) && bad.search(body, 0).is_none() { found.push(p.to_vec()); }
    }
    found
}

fn deref_edits(source: &[char], name: &[char], widths: &BTreeMap<Text, Text>) -> BTreeMap<Text, Vec<Edit>> {
    let Some(span) = find(source, name) else { return BTreeMap::new() };
    let clean = blank(source);
    let mut found: BTreeMap<Text, Vec<Edit>> = BTreeMap::new();
    let read = rx(&[&cs(&format!(
        r"(?:(?<=[=({{,;}}+\-*/&|^<>?:!~\[])|(?<=\breturn)|(?<!\bsizeof)\(\s*(?:{INTEGER}|f32)\s*\))(?P<gap>\s*)\*\s*(?=\()"))], 0);
    let cast_first = rx(&[&cs(r"\s*\(?\s*[A-Za-z_]\w*(?:\s+\w+)*\s*\*+\s*\)")], 0);
    for (sym, kind) in widths {
        if !["s16", "u16", "s32"].iter().any(|k| cs(k) == *kind)
            || rx(&[&cs(r"\bextern\s+(?:char|s8|u8)\s+"), &escape(sym), &cs(r"\s*\[\s*\]\s*;")], 0).search(&clean, 0).is_none() { continue; }
        let mut names = vec![sym.clone()];
        names.extend(aliases(&clean[span.0..span.1], sym));
        for hit in finditer(&read, &clean, span.0, span.1) {
            let he = hit[1].unwrap();
            let Some(end) = closing(&clean, he) else { continue };
            let inner = sl(&clean, he + 1, end.wrapping_sub(1));
            if cast_first.match_at(inner, 0).is_some() || !names.iter().any(|t| index_of(inner, t).is_some()) { continue; }
            found.entry(sym.clone()).or_default().push((he, he, join(&[&cs("("), kind, &cs(" *)")])));
        }
    }
    found
}

pub fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut e = edits.to_vec();
    e.sort_by(|a, b| b.cmp(a));
    let mut s = source.to_vec();
    for (a, b, t) in e { s = join(&[&s[..a], &t, &s[b..]]); }
    s
}

fn all_edits<'a, K: 'a>(m: impl Iterator<Item = &'a Vec<Edit>>) -> Vec<Edit> { m.flatten().cloned().collect() }

/// `variants(source, name, asm='')`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut out: Vec<(Text, Text)> = vec![];
    let push = |out: &mut Vec<(Text, Text)>, fam: &str, t: Text| out.push((cs(fam), t));
    let tables = index_edits(source, name, &register_widths(asm, true));
    if tables.len() > 1 { push(&mut out, "asm_table_index_read", apply(source, &all_edits::<()>(tables.values()))); }
    for e in tables.values() { push(&mut out, "asm_table_index_read", apply(source, e)); }
    let w = widths(asm);
    let helpers = identity_helpers(source);
    let per: Vec<Vec<Edit>> = w.iter().map(|(sym, kind)| edits_for(source, name, sym, kind, &helpers)).filter(|e| !e.is_empty()).collect();
    if per.len() > 1 { push(&mut out, "asm_symbol_read_width", apply(source, &all_edits::<()>(per.iter()))); }
    for e in &per { push(&mut out, "asm_symbol_read_width", apply(source, e)); }
    let offsets = offset_edits(source, name, &offset_widths(asm).ok()?).ok()?;
    if offsets.len() > 1 { push(&mut out, "asm_offset_read_width", apply(source, &all_edits::<()>(offsets.values()))); }
    for e in offsets.values() { push(&mut out, "asm_offset_read_width", apply(source, e)); }
    let aw = register_widths(asm, false);
    let address = address_edits(source, name, &aw).ok()?;
    if address.len() > 1 { push(&mut out, "asm_address_read_width", apply(source, &all_edits::<()>(address.values()))); }
    for e in address.values() { push(&mut out, "asm_address_read_width", apply(source, e)); }
    let deref = deref_edits(source, name, &aw);
    if deref.len() > 1 { push(&mut out, "asm_byte_table_deref_width", apply(source, &all_edits::<()>(deref.values()))); }
    for e in deref.values() { push(&mut out, "asm_byte_table_deref_width", apply(source, e)); }
    if let Some(span) = find(source, name) {
        let clean = blank(source);
        let re = rx(&[&cs(r"\(\s*int\s*\)\s*(?P<lit>\d+\.\d*(?:[eE][-+]?\d+)?[fF])")], 0);
        let hay = &clean[..span.1];
        let casts: Vec<Edit> = re.find_all(hay).iter().filter(|m| m[0].unwrap() >= span.0)
            .map(|m| (m[0].unwrap(), m[1].unwrap(), grp(hay, m, 1).unwrap().to_vec())).collect();
        if !casts.is_empty() { push(&mut out, "float_literal_int_cast", apply(source, &casts)); }
    }
    let mut unique: Vec<(Text, Text)> = vec![];
    for (f, c) in out { if c != source && !unique.iter().any(|u| u.1 == c) { unique.push((f, c)); } }
    unique.truncate(LIMIT);
    Some(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "asm_symbol_read_width.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(match variants(&text(a[0]), &text(a[1]), &asm) {
                Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
