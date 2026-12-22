//! symbol_row_arrays.py: m2c's `*(s32 *)((i * 2) + ((row * 0x12C) + &D_X))` written back as the two-dimensional table
//! `D_X[row][i]`. `variants(source, name, header)` answers `Err(())` (`ni`) where the Python raises (an offset
//! literal `int(text, 0)` cannot read: a leading-zero decimal, or one beyond 128 bits).
//! The declarations of a table's symbols are removed one symbol at a time in sorted order (Python walks a set).
use super::csource::{blank, find, sub};
use super::indexed_symbol_records::{offset_temps, split, terms, wrapped, Temps, Terms, SYMBOL};
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL, MULTILINE};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const FAMILY: &str = "symbol_row_arrays";
const MAX_ROW: i128 = 16;
const BYTE_DECLARED: [&str; 7] = ["M2C_UNK", "?", "char", "u8", "s8", "unsigned char", "signed char"];
const BYTE_CASTS: [&str; 3] = ["char", "u8", "s8"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}
fn types(size: i128, signed: usize) -> &'static str {
    match (size, signed) {
        (1, 0) => "u8",
        (1, _) => "s8",
        (2, 0) => "u16",
        (2, _) => "s16",
        (4, 0) => "u32",
        _ => "s32",
    }
}

/// `{symbol: (type, is an array)}` of the externs before the function.
fn declared_of(head: &[char]) -> BTreeMap<Text, (Text, bool)> {
    let p = rx(
        &[&cs(&format!(
            r"^[ \t]*extern[ \t]+(?P<type>[A-Za-z_?][\w \t]*?)[ \t]*(?<![\w])(?P<sym>{SYMBOL})\s*(?P<array>(?:\[[^\]\n]*\])+)?\s*;"
        ))],
        MULTILINE,
    );
    let mut out = BTreeMap::new();
    for m in p.find_all(head) {
        let g = |n: &str| {
            let i = p.names[n];
            m[2 * i].map(|a| &head[a..m[2 * i + 1].unwrap()])
        };
        let kind: Text = {
            let mut words: Vec<String> = vec![];
            for w in g("type").unwrap().split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()) {
                words.push(st(w));
            }
            cs(&words.join(" "))
        };
        out.insert(g("sym").unwrap().to_vec(), (kind, g("array").is_some()));
    }
    out
}

type Access = (usize, usize, Text, i128, Vec<(Text, i128)>);

fn byte_terms(inner: &[char], cast: Option<&[char]>, temps: &Temps, at: usize, declared: &BTreeMap<Text, (Text, bool)>) -> R<Option<Terms>> {
    if let Some(c) = cast {
        if !BYTE_CASTS.contains(&st(c).as_str()) {
            return Ok(None);
        }
    }
    let (mut tables, mut column): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
    let mut rest: Vec<Terms> = vec![];
    let sym = format!(r"((?&))?\s*({SYMBOL})");
    let stray = re(r"[=,;?{}]|&&|\|\|");
    for part in split(strip(inner), "+") {
        let bare: Text = if wrapped(&part) { strip(&part[1..part.len() - 1]).to_vec() } else { part.clone() };
        let symbol = full(&sym, &bare);
        if let Some(s) = &symbol {
            let name = group(&bare, s, 2).to_vec();
            let amp = s[2].is_some();
            if amp || declared.get(&name).map_or(false, |d| d.1) {
                tables.push(name);
                continue;
            }
            if declared.contains_key(&name) {
                column.push(bare);
                continue;
            }
        }
        match terms(&part, temps, at, &[])? {
            None => {
                if stray.search(&bare, 0).is_some() {
                    return Ok(None);
                }
                column.push(bare);
            }
            Some(t) => rest.push(t),
        }
    }
    if tables.len() != 1 || column.len() != 1 || rest.iter().any(|t| !t.0.is_empty()) {
        return Ok(None);
    }
    let kind = declared.get(&tables[0]).map(|d| st(&d.0)).unwrap_or_default();
    if !BYTE_DECLARED.contains(&kind.as_str()) {
        return Ok(None);
    }
    let constant: i128 = rest.iter().map(|t| t.1).sum();
    let mut indices: Vec<(Text, i128)> = rest.iter().flat_map(|t| t.2.iter().cloned()).collect();
    indices.push((column.remove(0), 1));
    Ok(Some((tables, constant, indices)))
}

fn accesses(body: &[char], temps: &Temps, declared: &BTreeMap<Text, (Text, bool)>) -> R<Vec<Access>> {
    let access = re(r"\*\s*(?:\(\s*(?P<type>[A-Za-z_]\w*)\s*\*\s*\)\s*)?(?=\()|\*\s*\(\s*(?=\(\s*[A-Za-z_]\w*\s*\*)");
    let gt = access.names["type"];
    let nested_re = rx(&[&cs(r"\s*\(\s*[A-Za-z_]\w*\s*\*\s*\)\s*(\(.*\))\s*\Z")], DOTALL);
    let sym_word = re(&format!(r"\b{SYMBOL}\b"));
    let shift = re(r"<<[ \t]*([1-9]|1[0-5])\b");
    let mut found = vec![];
    for m in access.find_all(body) {
        let mend = m[1].unwrap();
        let from = if body[mend - 1] == '(' { mend - 1 } else { mend };
        let Some(opening) = (from.min(body.len())..body.len()).find(|&i| body[i] == '(') else { continue };
        let Some(stop) = close(body, opening, '(', ')').filter(|&s| s != 0) else { continue };
        let mut inner = body[opening + 1..stop - 1].to_vec();
        let cast: Option<Text> = m[2 * gt].map(|a| body[a..m[2 * gt + 1].unwrap()].to_vec());
        if cast.is_none() {
            if let Some(n) = nested_re.match_at(&inner, 0) {
                let w = group(&inner, &n, 1).to_vec();
                if wrapped(&w) {
                    inner = w[1..w.len() - 1].to_vec();
                }
            }
        }
        if sym_word.search(&inner, 0).is_none() {
            continue;
        }
        inner = sub_with_shift(&shift, &inner)?;
        let mut t = terms(&inner, temps, m[0].unwrap(), &[])?;
        if t.as_ref().map_or(true, |t| t.0.len() != 1) {
            t = byte_terms(&inner, cast.as_deref(), temps, m[0].unwrap(), declared)?;
        }
        let Some(t) = t else { continue };
        if t.0.len() != 1 || t.2.is_empty() {
            continue;
        }
        let symbol = t.0[0].clone();
        let address = i128::from_str_radix(&st(&symbol[2..]), 16).map_err(|_| ())? + t.1;
        found.push((m[0].unwrap(), stop, symbol, address, t.2));
    }
    Ok(found)
}

fn sub_with_shift(shift: &Regex, inner: &[char]) -> R<Text> {
    Ok(super::csource::sub_with(shift, inner, |t, m| {
        let n: u32 = st(group(t, m, 1)).parse().unwrap();
        cs(&format!("* {}", 1i128 << n))
    }))
}

fn tables_of(accesses: &[Access]) -> Vec<(i128, i128, i128)> {
    let mut scales: BTreeMap<Text, BTreeSet<i128>> = BTreeMap::new();
    for a in accesses {
        scales.entry(a.2.clone()).or_default().extend(a.4.iter().map(|x| x.1));
    }
    let mut tables = vec![];
    for (symbol, found) in &scales {
        let stride = *found.iter().max().unwrap();
        let sizes: Vec<i128> = [1i128, 2, 4]
            .into_iter()
            .filter(|&s| s < stride && stride % s == 0 && found.iter().all(|&f| f == s || f == stride))
            .collect();
        let small: Vec<i128> = sizes.iter().copied().filter(|s| found.contains(s)).collect();
        if small.len() == 1 && stride >= 8 {
            tables.push((i128::from_str_radix(&st(&symbol[2..]), 16).unwrap(), stride, small[0]));
        }
    }
    tables
}

fn place(address: i128, indices: &[(Text, i128)], table: (i128, i128, i128)) -> Option<(Text, Text)> {
    let (base, stride, size) = table;
    let offset = address - base;
    let outer: Vec<&Text> = indices.iter().filter(|i| i.1 == stride).map(|i| &i.0).collect();
    let inner: Vec<&Text> = indices.iter().filter(|i| i.1 == size).map(|i| &i.0).collect();
    if offset < 0 || offset % size != 0 || outer.len() > 1 || inner.len() > 1 || outer.len() + inner.len() != indices.len() {
        return None;
    }
    let rows = offset.div_euclid(stride);
    let column = offset.rem_euclid(stride) / size;
    if rows > MAX_ROW || (!outer.is_empty() && rows != 0) {
        return None;
    }
    let row: Text = if let Some(o) = outer.first() { (*o).clone() } else { cs(&rows.to_string()) };
    if inner.is_empty() {
        return Some((row, cs(&column.to_string())));
    }
    let col: Text = if column != 0 { cs(&format!("{} + {column}", st(inner[0]))) } else { inner[0].clone() };
    Some((row, col))
}

/// `variants(source, name, header='')`, renamed tables included.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    // A project renames its tables as it understands them. A byte-declared array under another name stands in as an
    // address no other symbol is near, and gets its name back in every child.
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let named = re_m(r"^[ \t]*extern[ \t]+(?:char|u8|s8|M2C_UNK|unsigned[ \t]+char|signed[ \t]+char)[ \t]+([A-Za-z_]\w*)\s*\[\s*\]\s*;");
    let address = full_name();
    let mut stands: Vec<(Text, Text)> = vec![];
    for m in named.find_all(slice(source, 0, span.0)) {
        let real = group(source, &m, 1).to_vec();
        let word = re(&format!(r"\b{}\b", st(&real)));
        if address.match_at(&real, 0).is_none() && word.search(header, 0).is_none() {
            stands.push((real, cs(&format!("D_{:08X}", 0xF000_0000u32 + 0x10000 * stands.len() as u32))));
        }
    }
    let renamed = |text: &[char], from: &[char], to: &[char]| sub(&re(&format!(r"\b{}\b", st(from))), text, to);
    let stood = stands.iter().fold(source.to_vec(), |text, (real, stand)| renamed(&text, real, stand));
    let children = rows_of(&stood, name, header)?;
    Ok(children
        .into_iter()
        .map(|(family, child)| (family, stands.iter().fold(child, |text, (real, stand)| renamed(&text, stand, real))))
        .collect())
}

fn full_name() -> Regex {
    re(&format!(r"(?:{SYMBOL})\Z"))
}

fn rows_of(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let (mut head, tail) = (slice(source, 0, span.0).to_vec(), slice_from(source, span.1).to_vec());
    let original = slice(source, span.0, span.1).to_vec();
    let (original, _) = offset_temps(&original, &blank(&original));
    let body = blank(&original);
    let mut temps: Temps = vec![];
    let temp_re = re_m(r"^[ \t]*([A-Za-z_]\w*)\s*=\s*([^=;][^;]*);");
    for m in temp_re.find_all(&body) {
        let (key, value) = (group(&body, &m, 1).to_vec(), strip(group(&body, &m, 2)).to_vec());
        match temps.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1.push((m[0].unwrap(), value)),
            None => temps.push((key, vec![(m[0].unwrap(), value)])),
        }
    }
    let declared = declared_of(&head);
    let all = accesses(&body, &temps, &declared)?;
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut used: Vec<(Text, BTreeSet<Text>, i128, i128)> = vec![];
    for table in tables_of(&all) {
        let (base, stride, size) = table;
        let rows = cs(&format!("D_{base:08X}"));
        let mut mine: Vec<(usize, usize, Text)> = vec![];
        let mut symbols: BTreeSet<Text> = BTreeSet::new();
        symbols.insert(rows.clone());
        for (a, b, symbol, address, indices) in &all {
            let later = i128::from_str_radix(&st(&symbol[2..]), 16).map_err(|_| ())? - base;
            if *symbol != rows && !(0 < later && later <= MAX_ROW * stride && later % stride == 0 && indices.iter().all(|i| i.1 == size)) {
                continue;
            }
            match place(*address, indices, table) {
                None => {
                    mine.clear();
                    break;
                }
                Some((r, c)) => {
                    let mut t = rows.clone();
                    t.push('[');
                    t.extend(r);
                    t.extend(cs("]["));
                    t.extend(c);
                    t.push(']');
                    mine.push((*a, *b, t));
                    symbols.insert(symbol.clone());
                }
            }
        }
        if mine.is_empty() || symbols.iter().any(|s| re(&format!(r"\b{}\b", st(s))).search(header, 0).is_some()) {
            continue;
        }
        let mut left = body.clone();
        for (a, b, _) in &mine {
            for k in *a..(*b).min(left.len()) {
                left[k] = ' ';
            }
        }
        if symbols.iter().any(|s| re(&format!(r"\b{}\b", st(s))).search(&left, 0).is_some()) {
            continue;
        }
        edits.extend(mine);
        used.push((rows, symbols, stride / size, size));
    }
    edits.sort();
    if used.is_empty() || edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return Ok(vec![]);
    }
    let mut text = original.clone();
    for (a, b, replacement) in edits.iter().rev() {
        let mut out = slice(&text, 0, *a).to_vec();
        out.extend_from_slice(replacement);
        out.extend_from_slice(slice_from(&text, *b));
        text = out;
    }
    for (temp, _) in &temps {
        let t = st(temp);
        let uses = re(&format!(r"\b{t}\b")).find_all(&blank(&text)).len();
        let assign_pat = re_m(&format!(r"^[ \t]*{t}\s*=[^=;][^;]*;[ \t]*\n"));
        let decl_pat = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{t}\s*;[ \t]*\n"));
        let assigned = assign_pat.find_all(&text).len();
        let has_decl = decl_pat.search(&text, 0).is_some();
        if assigned > 0 && has_decl && uses == assigned + 1 {
            text = sub(&assign_pat, &text, &[]);
            text = sub(&decl_pat, &text, &[]);
        }
    }
    for (_, symbols, _, _) in &used {
        for symbol in symbols {
            let s = st(symbol);
            let declaration = re_m(&format!(r"^[ \t]*extern[ \t]+[\w \t]+?[ \t*]{s}\s*(?:\[[^\]\n]*\])*\s*;[^\n]*\n"));
            head = sub(&declaration, &head, &[]);
            if re(&format!(r"\b{s}\b")).search(&head, 0).is_some() {
                return Ok(vec![]);
            }
        }
    }
    let mut out = vec![];
    for signed in 0..2usize {
        let mut declared_text: Text = vec![];
        for (rows, _, count, size) in &used {
            declared_text.extend(cs(&format!("extern {} {}[][{count}];\n", types(*size, signed), st(rows))));
        }
        let mut t = head.clone();
        t.extend(declared_text);
        t.push('\n');
        t.extend_from_slice(&text);
        t.extend_from_slice(&tail);
        out.push((FAMILY.to_string(), t));
    }
    Ok(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_row_arrays.variants" => Some(match variants(&text(a[0]), &text(a[1]), &if a.len() > 2 { text(a[2]) } else { vec![] }) {
            Err(()) => "ni".to_string(),
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_renamed_table_gets_its_rows_too() {
        let source = cs("extern char gEntries[];\nvoid f(s32 g, s32 i) {\n    h(*(s32 *)((i * 4) + ((g * 0xC) + gEntries)));\n}\n");
        let out: Vec<String> = variants(&source, &cs("f"), &[]).unwrap().into_iter().map(|(_, c)| st(&c)).collect();
        assert!(out.iter().any(|c| c.contains("extern s32 gEntries[][3];") && c.contains("h(gEntries[g][i]);")), "{out:?}");
    }
}
