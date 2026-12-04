//! symbol_width_repairs.py: the width of a symbol's accesses, back from the bytes m2c's `char` array gave them.
//! Complete for every argument except one: `_unknown_casts` picks `max(set(found), key=found.count)`, whose tie-break
//! is Python's string-hash order, so a tie between two widths answers `None` (keep the Python).
use super::csource::{blank, find, find_char, sl, strip};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, re};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::{BTreeSet, HashSet};

type Text = Vec<char>;
type Edit = (usize, usize, Text);
type Out = Vec<(String, Text)>;

const FAMILY: &str = "symbol_access_width";
const SIGNED_HALFWORD_LOAD: &str = "relocated_signed_halfword_load";
const SIGNED_BYTE_LOAD: &str = "relocated_signed_byte_load";
const OPS: &str = r"(lw|sw|lwu|lh|lhu|sh|lb|lbu|sb|lwc1|swc1|ldc1|sdc1)";

fn width_of(op: &str) -> &'static str {
    match op {
        "lw" | "sw" => "s32", "lwu" => "u32", "lh" | "sh" => "s16", "lhu" => "u16", "lb" | "sb" => "s8", "lbu" => "u8",
        "lwc1" | "swc1" => "f32", _ => "f64",
    }
}

fn st(t: &[char]) -> String { t.iter().collect() }
fn esc(t: &str) -> String { escape(&cs(t)).iter().collect() }

pub fn accesses(asm: &[char], symbol: &str) -> Vec<&'static str> {
    re(&format!(r"\b{OPS}\s+\$\w+\s*,\s*%lo\(\s*{}\s*\)", esc(symbol))).find_all(asm).iter()
        .map(|h| width_of(&st(grp(asm, h, 1).unwrap()))).collect()
}

/// `widths(asm, symbol)`.
pub fn widths(asm: &[char], symbol: &str) -> BTreeSet<&'static str> { accesses(asm, symbol).into_iter().collect() }

fn apply(source: &[char], chosen: &[&Vec<Edit>]) -> Text {
    let mut all: Vec<Edit> = chosen.iter().flat_map(|g| g.iter().cloned()).collect();
    all.sort();
    all.reverse();
    let mut text = source.to_vec();
    for (at, _, insert) in all {
        let at = at.min(text.len());
        let tail = text.split_off(at);
        text.extend(insert);
        text.extend(tail);
    }
    text
}

fn unknown_casts(source: &[char], clean: &[char], opening: usize, end: usize, asm: &[char]) -> Option<Out> {
    let region = sl(clean, opening, end).to_vec();
    let casts = re(&format!(r"\(\s*(M2C_UNK|f32|f64|s16|s32|s8|u16|u32|u8)\s*\*\s*\)\s*\(+\s*\(\s*s8\s*\*\s*\)\s*\(*\s*&\s*({IDENT})\b")).find_all(&region);
    let mut symbols: Vec<String> = vec![];
    for m in &casts { let s = st(grp(&region, m, 2).unwrap()); if !symbols.contains(&s) { symbols.push(s); } }
    let mut result: Out = vec![];
    for symbol in symbols {
        let mine: Vec<&Vec<Option<usize>>> = casts.iter().filter(|m| st(grp(&region, m, 2).unwrap()) == symbol).collect();
        let found = accesses(asm, &symbol);
        if found.is_empty() || found.iter().all(|k| *k == "s32") { continue; }
        let kinds_of = |m: &Vec<Option<usize>>| st(grp(&region, m, 1).unwrap());
        if mine.iter().all(|m| kinds_of(m) != "M2C_UNK") && mine.iter().all(|m| found.contains(&kinds_of(m).as_str())) { continue; }
        let mut choices: Vec<Vec<&str>> = vec![];
        if found.len() == mine.len() { choices.push(found.clone()); }
        let distinct: BTreeSet<&str> = found.iter().copied().collect();
        let counts: Vec<(&str, usize)> = distinct.iter().map(|k| (*k, found.iter().filter(|x| *x == k).count())).collect();
        let best = counts.iter().map(|c| c.1).max().unwrap();
        let tops: Vec<&str> = counts.iter().filter(|c| c.1 == best).map(|c| c.0).collect();
        if tops.len() > 1 { return None; }
        choices.push(vec![tops[0]; mine.len()]);
        for kinds in choices {
            let mut pairs: Vec<(&&Vec<Option<usize>>, &&str)> = mine.iter().zip(kinds.iter()).collect();
            pairs.sort_by_key(|p| std::cmp::Reverse(span(p.0, 0).0));
            let mut text = source.to_vec();
            for (m, kind) in pairs {
                let (a, b) = span(m, 1);
                let at = opening + a;
                let tail = text.split_off((at).min(text.len()));
                text.extend(cs(kind));
                text.extend(tail.into_iter().skip(b - a));
            }
            if text != source && !result.iter().any(|(_, t)| *t == text) { result.push((FAMILY.to_string(), text)); }
        }
    }
    Some(result)
}

/// `variants(source, name, asm)`; `None` on a width tie in `_unknown_casts`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Out> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() { return Some(vec![]); }
    let clean = blank(source);
    let o = find_char(&clean, '{', sp.0);
    if o < 0 || o as usize >= sp.1 { return Some(vec![]); }
    let opening = o as usize;
    let Some(end) = close(&clean, opening, '{', '}') else { return Some(vec![]) };
    let outside = [clean[..sp.0].to_vec(), clean[sp.1.min(clean.len())..].to_vec()].concat();
    let mut groups: Vec<Vec<Edit>> = vec![];
    let region = sl(&clean, opening, end).to_vec();
    let decl = rx(&[&cs(&format!(r"^[ \t]*extern\s+char\s+({IDENT})\s*\[\s*\]\s*;"))], MULTILINE);
    for declared in decl.find_all(&outside) {
        let symbol = st(grp(&outside, &declared, 1).unwrap());
        let types = widths(asm, &symbol);
        let word: BTreeSet<&str> = types.iter().copied().filter(|t| *t != "s8" && *t != "u8").collect();
        if types.is_empty() || types.len() != word.len() { continue; }
        let kind: Option<&str> = if word.len() == 2 && word.contains("u16") && word.contains("s16") { Some("u16") }
            else if word.len() == 1 { word.iter().next().copied() } else { None };
        let mut hits = vec![];
        let mut broke = false;
        for hit in re(&format!(r"\*\s*\(\s*{}\s*\+", esc(&symbol))).find_all(&region) {
            let star = opening + span(&hit, 0).0;
            let paren = find_char(&clean, '(', star);
            if paren < 0 || close(&clean, paren as usize, '(', ')').is_none() { broke = true; break; }
            hits.push(star);
        }
        if broke { continue; }
        let kinds: Vec<&str> = match kind {
            None => { let k = accesses(asm, &symbol); if k.len() != hits.len() { continue; } k }
            Some(k) => vec![k; hits.len()],
        };
        if !hits.is_empty() {
            groups.push(hits.iter().zip(kinds.iter()).map(|(&star, each)| (star + 1, star + 1, cs(&format!("({each} *)")))).collect());
        }
    }
    let mut result: Out = vec![];
    if groups.len() > 1 { result.push((FAMILY.to_string(), apply(source, &groups.iter().collect::<Vec<_>>()))); }
    for g in &groups { result.push((FAMILY.to_string(), apply(source, &[g]))); }
    result.extend(unknown_casts(source, &clean, opening, end, asm)?);
    result.truncate(6);
    Some(result)
}

/// `guarded_indexed_variants(source, name, asm)`.
pub fn guarded_indexed_variants(source: &[char], name: &[char], asm: &[char]) -> Out {
    let Some(sp) = find(source, name) else { return vec![] };
    if asm.is_empty() { return vec![]; }
    let clean = blank(source);
    let pattern = re(&format!(
        r"\*\s*\(*\s*\(\s*(s32)\s*\*\s*\)\s*(\()\s*\(*\s*\(\s*(?:s8|u8|char)\s*\*\s*\)\s*\(*\s*&\s*({IDENT})\s*\)*\s*\+"));
    let mut result: Out = vec![];
    for hit in finditer(&pattern, &clean, sp.0, sp.1) {
        let Some(end) = close(&clean, span(&hit, 2).0, '(', ')') else { continue };
        if re(r"\s*\)*\s*==\s*0\b").match_at(sl(&clean, end, sp.1), 0).is_none() { continue; }
        let kinds = widths(asm, &st(grp(&clean, &hit, 3).unwrap()));
        if !(kinds.len() == 1 && (kinds.contains("u8") || kinds.contains("s8"))) { continue; }
        let (a, b) = span(&hit, 1);
        result.push((FAMILY.to_string(), [source[..a].to_vec(), cs(kinds.iter().next().unwrap()), source[b..].to_vec()].concat()));
        if result.len() == 2 { break; }
    }
    result
}

fn signed_halfword_symbols(rows: &[(Text, Text)]) -> HashSet<String> {
    let halfword = format!(r"lh (\$\w+, %lo\(({IDENT})\)\(\$\w+\))");
    let mut out = HashSet::new();
    for (target, candidate) in rows {
        if let Some(r) = fullmatch(&[&cs(&halfword)], 0, target) {
            let want = [cs("lw "), grp(target, &r, 1).unwrap().to_vec()].concat();
            if *candidate == want { out.insert(st(grp(target, &r, 2).unwrap())); }
        }
    }
    out
}

fn prioritize_source_offset(part: &View, offset: &str) -> Option<Edit> {
    let pat = re(&format!(
        r"\s*(s32\s+{IDENT}\s*=\s*0\s*;)\s*(s16\s*\*\s*{IDENT}\s*=\s*{IDENT}\s*;)\s*s32\s+{offset}\s*=\s*0\s*,\s*({IDENT})\s*=\s*0\s*;"));
    let t = &part.clean[..part.end.min(part.clean.len())];
    let m = pat.match_at(t, part.opening + 1)?;
    let (s, e) = span(&m, 0);
    if sl(&part.source, s, e) != &t[s..e] { return None; }
    let lead: Text = t[s..e].iter().take_while(|c| crate::scan::py_isspace(**c)).copied().collect();
    let d = [lead, cs(&format!("s32 {offset} = 0; ")), grp(t, &m, 2).unwrap().to_vec(), cs(" "), grp(t, &m, 1).unwrap().to_vec(),
             cs(" s32 "), grp(t, &m, 3).unwrap().to_vec(), cs(" = 0;")].concat();
    Some((s, e, d))
}

/// `signed_halfword_load_variants(source, name, rows)`; `rows` as `(target, candidate)` (the first field is ignored).
pub fn signed_halfword_load_variants(source: &[char], name: &[char], rows: &[(Text, Text)]) -> Out {
    let symbols = signed_halfword_symbols(rows);
    if symbols.is_empty() { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let pat = re(&format!(
        r"(?<=[;{{}}])\s*({IDENT}\s*=\s*\*\s*\(\s*(volatile\s+s32)\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*;)"));
    let mut result: Out = vec![];
    for hit in finditer(&pat, &part.clean, part.opening + 1, part.end) {
        if !symbols.contains(&st(grp(&part.clean, &hit, 3).unwrap())) { continue; }
        let (start, end) = span(&hit, 1);
        if sl(source, start, end) != &part.clean[start..end] { continue; }
        let (a, b) = span(&hit, 2);
        let signed = [source[start..a].to_vec(), cs("s16"), source[b..end].to_vec()].concat();
        let stage: Edit = (start, end, [cs("do { "), signed, cs(" } while (0);")].concat());
        if let Some(earlier) = prioritize_source_offset(&part, &st(grp(&part.clean, &hit, 4).unwrap())) {
            result.push((SIGNED_HALFWORD_LOAD.into(), edit(source, &[earlier, stage.clone()])));
        }
        result.push((SIGNED_HALFWORD_LOAD.into(), edit(source, &[stage])));
        result.push((SIGNED_HALFWORD_LOAD.into(), edit(source, &[(a, b, cs("volatile s16"))])));
    }
    result.truncate(6);
    result
}

/// `signed_byte_base_variants(source, name, rows, header)`; `None` where `int(...)` would not fit 128 bits.
pub fn signed_byte_base_variants(source: &[char], name: &[char], rows: &[(Text, Text)], header: &[char]) -> Option<Out> {
    let byte_load = cs(r"lb \$\w+, %lo\((D_[0-9A-Fa-f]+)\)\(\$\w+\)");
    let hex = |t: &[char]| u128::from_str_radix(&st(&t[2..]), 16).ok();
    let (mut symbols, mut loads): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    for (target, candidate) in rows {
        let Some(left) = fullmatch(&[&byte_load], 0, target) else { continue };
        let l1 = grp(target, &left, 1).unwrap().to_vec();
        loads.push(l1.clone());
        if let Some(right) = fullmatch(&[&byte_load], 0, candidate) {
            let r1 = grp(candidate, &right, 1).unwrap();
            if hex(r1)? == hex(&l1)?.checked_add(1)? && !symbols.contains(&l1) { symbols.push(l1); }
        }
    }
    symbols.retain(|s| loads.iter().filter(|l| *l == s).count() == 1);
    if symbols.is_empty() { return Some(vec![]); }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let context = [blank(header), cs("\n"), part.clean[..part.opening].to_vec()].concat();
    let macros: HashSet<String> = rx(&[&cs(&format!(r"^[ \t]*#\s*(?:define|undef)\s+({IDENT})"))], MULTILINE)
        .find_all(&context).iter().map(|m| st(grp(&context, m, 1).unwrap())).collect();
    if macros.contains("s8") || macros.contains("u16") { return Some(vec![]); }
    let pat = re(&format!(r"\b{IDENT}\s*=\s*({IDENT})\s*\(\s*\*\s*\(\s*\(\s*(u16)\s*\*\s*\)\s*\(\s*({IDENT})\s*\+\s*{IDENT}\s*\)\s*\)\s*\)\s*;"));
    let mut out: Out = vec![];
    let body = part.body().to_vec();
    for hit in finditer(&pat, &part.clean, part.opening + 1, part.end) {
        let helper = st(grp(&part.clean, &hit, 1).unwrap());
        let symbol = st(grp(&part.clean, &hit, 3).unwrap());
        if !symbols.contains(&cs(&symbol)) || macros.contains(&helper) || macros.contains(&symbol) { continue; }
        if re(&format!(r"\bextern\s+char\s+{symbol}\s*\[\s*\]\s*;")).search(&context, 0).is_none() { continue; }
        if re(&format!(r"\bs8\s+{helper}\s*\(\s*s8\s+({IDENT})\s*\)\s*\{{\s*return\s+\1\s*;\s*\}}")).search(&context, 0).is_none() { continue; }
        if re(&format!(r"\b{symbol}\b")).find_all(&body).len() != 1 { continue; }
        let (a, b) = span(&hit, 2);
        if sl(source, a, b) == cs("u16").as_slice() { out.push((SIGNED_BYTE_LOAD.into(), edit(source, &[(a, b, cs("s8"))]))); }
    }
    out.truncate(3);
    Some(out)
}

/// `measured_halfword_update_variants(source, name, header, asm, rows)`; `None` on a width tie (see the module doc).
pub fn measured_halfword_update_variants(source: &[char], name: &[char], header: &[char], asm: &[char], rows: &[(Text, Text)]) -> Option<Out> {
    let pat = cs(&format!(r"\s*(lhu|lbu|sh|sb)\s+(\$\w+\s*,\s*%lo\(({IDENT})\)\(\$\w+\))\s*"));
    let (mut read, mut write): (BTreeSet<String>, BTreeSet<String>) = (BTreeSet::new(), BTreeSet::new());
    for (target, candidate) in rows {
        let (Some(a), Some(b)) = (fullmatch(&[&pat], 0, target), fullmatch(&[&pat], 0, candidate)) else { continue };
        if grp(target, &a, 2) != grp(candidate, &b, 2) { continue; }
        let (x, y) = (st(grp(target, &a, 1).unwrap()), st(grp(candidate, &b, 1).unwrap()));
        let sym = st(grp(target, &a, 3).unwrap());
        if x == "lhu" && y == "lbu" { read.insert(sym.clone()); }
        if x == "sh" && y == "sb" { write.insert(sym); }
    }
    let symbols: Vec<String> = read.intersection(&write).cloned().collect();
    if symbols.is_empty() { return Some(vec![]); }
    let context = blank(&[header.to_vec(), cs("\n"), source.to_vec()].concat());
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let body = sl(&blank(source), sp.0, sp.1).to_vec();
    let generated = variants(source, name, asm)?;
    let mut out: Out = vec![];
    for symbol in symbols {
        let e = esc(&symbol);
        if rx(&[&cs(&format!(r"^\s*#\s*(?:define|undef)\s+{e}\b"))], MULTILINE).search(&context, 0).is_some()
            || re(&format!(r"\b{IDENT}\s+\**\s*{e}\s*(?:[;,=)\[])")).search(&body, 0).is_some() { continue; }
        for (family, proposed) in generated.iter().rev() {
            if re(&format!(r"\*\s*\(\s*u16\s*\*\s*\)\s*\(\s*{e}\s*\+")).search(&blank(proposed), 0).is_some() {
                out.push((family.clone(), proposed.clone()));
                break;
            }
        }
    }
    let _ = strip;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let out = |v: Option<Out>| match v {
        Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        None => "ni".into(),
    };
    let rows = |x: &str| -> Vec<(Text, Text)> { items(x).into_iter().map(|r| { let p = items(r); (text(p[1]), text(p[2])) }).collect() };
    match name {
        "symbol_width_repairs.variants" => Some(out(variants(&text(a[0]), &text(a[1]), &text(a[2])))),
        "symbol_width_repairs.guarded_indexed_variants" => Some(out(Some(guarded_indexed_variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        "symbol_width_repairs.signed_halfword_load_variants" => Some(out(Some(signed_halfword_load_variants(&text(a[0]), &text(a[1]), &rows(a[2]))))),
        "symbol_width_repairs.signed_byte_base_variants" => Some(out(signed_byte_base_variants(&text(a[0]), &text(a[1]), &rows(a[2]), &text(a[3])))),
        "symbol_width_repairs.measured_halfword_update_variants" =>
            Some(out(measured_halfword_update_variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &rows(a[4])))),
        _ => None,
    }
}
