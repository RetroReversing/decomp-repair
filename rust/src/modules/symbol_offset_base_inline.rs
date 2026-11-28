//! symbol_offset_base_inline.py: a base pointer set before a loop from a symbol, `P = ((u8 *) Q) - K;`, whose reads are
//! all `P[N]`: read the symbol directly. `None` (keep the Python): a number token with non-ASCII digits (Python's `int`
//! reads them) or one that does not fit an `i128`.
use super::csource::{blank, find, rfind_char, find_char, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, slice, span, splice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "symbol_offset_base_inline";
const LIMIT: usize = 4;
const NUMBER: &str = r"0[xX][0-9A-Fa-f]+|\d+";
const TYPE: &str = r"(?:unsigned\s+)?(?:u8|s8|u16|s16|u32|s32|char|short|int|long|f32|f64|float|double)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_number(text)`: the signed value and whether it was hexadecimal.
fn number(text: &[char]) -> Option<(i128, bool)> {
    let t = strip(text);
    let sign: i128 = if t.first() == Some(&'-') { -1 } else { 1 };
    let mut digits = t;
    while let Some(&c) = digits.first() {
        if c == '+' || c == '-' { digits = &digits[1..]; } else { break; }
    }
    let digits = strip(digits);
    if digits.iter().any(|c| !c.is_ascii()) { return None; }
    let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
    let s: String = digits.iter().collect();
    let v = if hex { i128::from_str_radix(&s[2..], 16).ok()? } else { s.parse::<i128>().ok()? };
    Some((sign * v, hex))
}

fn spell(value: i128, hex: bool) -> Text {
    if hex {
        cs(&if value < 0 { format!("-0x{:X}", -value) } else { format!("0x{:X}", value) })
    } else {
        cs(&value.to_string())
    }
}

/// `_origin(clean, opening, end, base)`: the symbol a base names.
fn origin(clean: &[char], opening: usize, end: usize, base: &[char]) -> Option<Text> {
    if base.first() == Some(&'&') {
        return Some(base[1..].to_vec());
    }
    let window = slice(clean, opening, end);
    let b = esc(base);
    let sets = re(&format!(r"(?<![\w.>]){b}\s*=(?!=)")).find_all(window).len();
    let origins = re(&format!(r"(?<![\w.>]){b}\s*=\s*&\s*({IDENT})\s*;")).find_all(window);
    if sets != 1 || origins.len() != 1 {
        return None;
    }
    Some(group(window, &origins[0], 1).to_vec())
}

/// `_whole_line(clean, first, last, end)`.
fn whole_line(clean: &[char], first: usize, last: usize, end: usize) -> Option<(usize, usize)> {
    let begin = (rfind_char(clean, '\n', first) + 1) as usize;
    let mut stop = find_char(clean, '\n', last);
    if stop < 0 { stop = end as isize; }
    let stop = stop as usize;
    let has = |t: &[char]| !strip(t).is_empty();
    if has(slice(clean, begin, first)) || has(slice(clean, last, stop)) {
        return None;
    }
    Some((begin, stop + 1))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let clean = blank(source);
    let Some((start, end)) = find(source, name) else { return Some(vec![]) };
    let Some(opening) = (start..end.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    if super::pattern_repairs::contains(slice(&clean, opening, end), "volatile") {
        return Some(vec![]);
    }
    let assign = re(&format!(
        r"(?<![\w.>])({IDENT})\s*=\s*(?:\(\s*\(\s*({TYPE})\s*\*\s*\)\s*(&?\s*{IDENT})\s*\)|\(\s*({TYPE})\s*\*\s*\)\s*(&?\s*{IDENT}))\s*([-+])\s*({NUMBER})\s*;"
    ));
    let mut result: Vec<Text> = vec![];
    let ident_scope = slice(&clean, 0, opening);
    for hit in finditer(&assign, &clean, opening, end) {
        let pointer = group(&clean, &hit, 1);
        let sign = group(&clean, &hit, 6);
        let literal = group(&clean, &hit, 7);
        let cast = if hit[4].is_some() { group(&clean, &hit, 2) } else { group(&clean, &hit, 4) };
        let base_raw = if hit[6].is_some() { group(&clean, &hit, 3) } else { group(&clean, &hit, 5) };
        let base: Text = base_raw.iter().copied().filter(|&c| !py_isspace(c)).collect();
        let Some(symbol) = origin(&clean, opening, end, &base) else { continue };
        if re(&format!(r"\b{}\b", esc(&symbol))).search(ident_scope, 0).is_none() { continue; }
        let p = esc(pointer);
        let window = slice(&clean, opening, end);
        let declared = re(&format!(r"(?:register\s+)?{TYPE}\s*\*\s*{p}\s*;")).find_all(window);
        if declared.len() != 1 { continue; }
        let (d0, d1) = span(&declared[0], 0);
        let declaration = whole_line(&clean, opening + d0, opening + d1, end);
        let statement = whole_line(&clean, span(&hit, 0).0, span(&hit, 0).1, end);
        let (Some(declaration), Some(statement)) = (declaration, statement) else { continue };
        let delta = number(literal)?.0 * if sign == ['-'] { -1 } else { 1 };
        let mut edits: Option<Vec<Edit>> = Some(vec![(declaration.0, declaration.1, vec![]), (statement.0, statement.1, vec![])]);
        for u in re(&format!(r"(?<![\w.>]){p}\b")).find_all(window) {
            let (us, ue) = span(&u, 0);
            let at = opening + us;
            if (declaration.0 <= at && at < declaration.1) || (statement.0 <= at && at < statement.1) { continue; }
            let rest = slice(&clean, opening + ue, end);
            let access = re(&format!(r"\s*\[\s*(-?\s*(?:{NUMBER}))\s*\]")).match_at(rest, 0);
            let Some(access) = access else { edits = None; break };
            let (index, hex) = number(group(rest, &access, 1))?;
            let mut rep = cs("((");
            rep.extend_from_slice(cast);
            rep.extend(cs(" *) &"));
            rep.extend_from_slice(&symbol);
            rep.extend(cs(")["));
            rep.extend(spell(index + delta, hex));
            rep.push(']');
            edits.as_mut().unwrap().push((at, opening + ue + span(&access, 0).1, rep));
        }
        let Some(mut edits) = edits else { continue };
        if edits.len() == 2 { continue; }
        edits.sort();
        edits.reverse();
        let text = splice(source.to_vec(), &edits);
        if text != source && !result.contains(&text) {
            result.push(text);
        }
    }
    Some(result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "symbol_offset_base_inline.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
