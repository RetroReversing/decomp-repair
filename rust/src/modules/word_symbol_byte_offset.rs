//! word_symbol_byte_offset.py: a byte offset added to the address of a symbol m2c declared as one word, written as
//! byte arithmetic (`(u8 *)&X`, the read through the sum getting the word's type back).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, group, re, rstrip, slice, slice_from, Edit};
use super::cs;
use std::collections::BTreeSet;

const FAMILY: &str = "word_symbol_byte_offset";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// `_sum_site(clean, start, stop, low)`: `None` when `&X` at `[start, stop)` is no operand of a `+`, else the unary `*`
/// of the sum it is read through, or `-1` when the sum is only a value.
fn sum_site(clean: &[char], mut start: usize, mut stop: usize, low: usize) -> Option<i64> {
    let mut before;
    loop {
        // out through parentheses around the lone address
        before = rstrip(slice(clean, low, start));
        let after = slice_from(clean, stop);
        let after_l = super::pattern_repairs::lstrip(after);
        if !(before.last() == Some(&'(') && after_l.first() == Some(&')')) {
            break;
        }
        start = low + before.len() - 1;
        stop = clean.len() - after_l.len() + 1;
    }
    if before.last() == Some(&')') && re(r"\*\s*\)$").search(before, 0).is_some() {
        return None; // already cast: `(u8 *)&X`
    }
    let follows = re(r"\s*\+(?![+=])").match_at(slice_from(clean, stop), 0).is_some();
    if !(follows || re(r"(?<!\+)\+$").search(before, 0).is_some()) {
        return None;
    }
    let mut depth = 0i64;
    let mut at = start as i64 - 1;
    let mut found = false;
    while at >= low as i64 {
        let c = clean[at as usize];
        if ")]".contains(c) {
            depth += 1;
        } else if "([".contains(c) {
            if depth == 0 {
                found = true;
                break;
            }
            depth -= 1;
        } else if depth == 0 && ";{}".contains(c) {
            return Some(-1);
        }
        at -= 1;
    }
    if !found {
        return Some(-1);
    }
    let at = at as usize;
    if clean[at] != '(' || close_paren(clean, at).is_none() {
        return Some(-1);
    }
    let region = slice(clean, low, at);
    let after_cast = r"\(\s*(?:s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|int|char|short|long|M2C_UNK)\s*\**\s*\)";
    let star = re(&format!(r"(?:^|[=(,;{{}}+\-/&|^<>!?:]|\breturn|{after_cast})\s*(\*)\s*$")).search(region, 0);
    Some(star.map_or(-1, |m| (low + m[2].unwrap()) as i64))
}

/// `variants(source, name, header='')`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if !source.contains(&'&') {
        return vec![];
    }
    let (clean, low) = (&part.clean, part.opening + 1);
    let mut types: Vec<(Text, Text)> = vec![];
    for m in re(r"(?m)^[ \t]*extern\s+(s32|u32|int|M2C_UNK)\s+([A-Za-z_]\w*)\s*;").find_all(clean) {
        let kind = group(clean, &m, 1);
        let kind = if kind == &cs("M2C_UNK")[..] { cs("s32") } else { kind.to_vec() };
        let symbol = group(clean, &m, 2).to_vec();
        match types.iter_mut().find(|t| t.0 == symbol) {
            Some(t) => t.1 = kind,
            None => types.push((symbol, kind)),
        }
    }
    let mut found: Vec<(Text, Vec<Edit>)> = vec![];
    let visible = &clean[..part.end];
    for (symbol, kind) in &types {
        let sym: String = super::escape(symbol).iter().collect();
        let mut changes: Vec<Edit> = vec![];
        for hit in re(&format!(r"(?<![\w&])&\s*{sym}\b(?!\s*(?:\[|\.|->))")).find_all(visible) {
            let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
            if hs < low {
                continue;
            }
            let Some(star) = sum_site(clean, hs, he, low) else { continue };
            changes.push((hs, hs, cs("(u8 *)")));
            if star >= 0 {
                let mut cast = cs("(");
                cast.extend_from_slice(kind);
                cast.extend(cs(" *)"));
                changes.push((star as usize + 1, star as usize + 1, cast));
            }
        }
        if !changes.is_empty() {
            found.push((symbol.clone(), changes));
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let mut groups: Vec<Vec<usize>> = vec![];
    if found.len() > 1 {
        groups.push((0..found.len()).collect());
    }
    groups.extend((0..found.len()).map(|i| vec![i]));
    groups
        .iter()
        .take(LIMIT)
        .map(|g| {
            let all: BTreeSet<Edit> = g.iter().flat_map(|&i| found[i].1.iter().cloned()).collect();
            let edits: Vec<Edit> = all.into_iter().collect();
            (FAMILY.to_string(), edit(source, &edits))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "word_symbol_byte_offset.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
