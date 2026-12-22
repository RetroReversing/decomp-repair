//! double_literal_global.py: a double global the function only reads, written as the double literal its eight bytes hold.
//! Complete. `words` values are taken as `i128` (the callers pass non-negative ints; anything outside 0..2**64 has no literal).
use super::csource::{blank, splitlines, strip};
use super::float_literal_global::{py_repr, reads};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::{fullmatch, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "double_literal_global";
const LIMIT: usize = 8; // symbols with a child of their own; the combination takes every qualifying symbol
const SCAN: usize = 256; // symbols looked at per function

fn esc(t: &[char]) -> String { escape(t).iter().collect() }
fn txt(t: &[char]) -> String { t.iter().collect() }

/// `literal(value)`: the C literal whose f64 has exactly the bits `value`, or `None` when it is not a plausible literal.
pub fn literal(value: i128) -> Option<String> {
    if !(0..=0xFFFF_FFFF_FFFF_FFFFi128).contains(&value) { return None; }
    let bits = value as u64;
    let exponent = ((bits >> 52) & 0x7FF) as i64;
    if exponent == 0 || exponent == 0x7FF || !(1023 - 64 <= exponent && exponent < 1023 + 64) { return None; }
    let number = f64::from_bits(bits);
    if !number.is_finite() { return None; }
    let mut text = py_repr(number);
    if text.contains('e') || text.contains("inf") || text.contains("nan") { return None; }
    if !text.contains('.') { text.push_str(".0"); }
    Some(if text.starts_with('-') { format!("({text})") } else { text })
}

fn declared_double(symbol: &[char], texts: &[&[char]]) -> bool {
    let mut found = false;
    let pattern = re_m(&format!(r"^[ \t]*((?:(?:extern|static|const|volatile)[ \t]+)*)({IDENT})[ \t]*(\**)[ \t]*{}[ \t]*(\[[^\]]*\])?[ \t]*(?:=[^;]*)?;", esc(symbol)));
    for text in texts {
        let clean = blank(text);
        for m in finditer(&pattern, &clean, 0, clean.len()) {
            let ty = txt(group(&clean, &m, 2));
            let volatile = group(&clean, &m, 1).split(|c| crate::scan::py_isspace(*c)).any(|w| w == cs("volatile").as_slice());
            found = (ty == "f64" || ty == "double") && group(&clean, &m, 3).is_empty() && m[8].is_none() && !volatile;
        }
    }
    found
}

fn double_loads(symbol: &[char], asm: &[char]) -> bool {
    let mut loads = 0;
    let s = esc(symbol);
    let pattern = re(&format!(r"%(?:hi|lo|gp_rel)\(\s*{s}\s*(?:[+-][^)]*)?\)"));
    let comment = re(r"/\*.*?\*/");
    let codes: Vec<Text> = splitlines(asm).into_iter()
        .map(|line| strip(&sub(&comment, &cs(" "), line, 0)).to_vec())
        .filter(|c| !c.is_empty() && c.last() != Some(&':') && !c.starts_with(&cs(".")) && !c.starts_with(&cs("glabel")))
        .collect();
    let pair = re(&format!(r"lw\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let second = re(r"lw\s+\$\w+\s*,\s*%lo\([^)]*\)\s*\(\s*\$at\s*\)");
    let hi_at = re(r"lui\s+\$at\s*,\s*%hi\(");
    let ldc1 = re(&format!(r"ldc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let hi_sym = re(&format!(r"lui\s+\$at\s*,\s*%hi\(\s*{s}\s*\)"));
    // -mips1 has no ldc1: a double literal is two `lwc1` through $at, the second four bytes on
    let low = re(&format!(r"lwc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\)\s*\(\s*\$at\s*\)"));
    let high = re(&format!(r"lwc1\s+\$\w+\s*,\s*%lo\(\s*{s}\s*\+\s*(?:0x)?4\s*\)\s*\(\s*\$at\s*\)"));
    for (at, code) in codes.iter().enumerate() {
        if pattern.search(code, 0).is_none() { continue; }
        if hi_at.match_at(code, 0).is_some() { continue; }
        if ldc1.match_at(code, 0).is_some() { loads += 1; continue; }
        if low.match_at(code, 0).is_some() && at + 1 < codes.len() && high.match_at(&codes[at + 1], 0).is_some() { loads += 1; continue; }
        if high.match_at(code, 0).is_some() && at > 0 && low.match_at(&codes[at - 1], 0).is_some() { continue; }
        if pair.match_at(code, 0).is_some() && at > 0 && hi_sym.match_at(&codes[at - 1], 0).is_some()
            && at + 1 < codes.len() && second.match_at(&codes[at + 1], 0).is_some() { loads += 1; continue; }
        return false;
    }
    loads > 0
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char], words: &[(Text, i128)]) -> Vec<(String, Text)> {
    if words.is_empty() || asm.is_empty() { return vec![]; }
    let Some(part) = view(source, name) else { return vec![] };
    let mut outside = blank(slice(source, 0, part.opening));
    outside.push(' ');
    outside.extend(blank(slice_from(source, part.end)));
    let mut edits: Vec<Vec<Edit>> = vec![];
    let mut sorted: Vec<&(Text, i128)> = words.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted.truncate(SCAN);
    for (symbol, word) in sorted {
        if fullmatch(&[&cs(IDENT)], 0, symbol).is_none() || symbol == name { continue; }
        let Some(text) = literal(*word) else { continue };
        if !double_loads(symbol, asm) || !declared_double(symbol, &[header, source]) { continue; }
        let Some(spans) = reads(&part, symbol) else { continue };
        let uses = re(&format!(r"(?<![\w.]){}\b", esc(symbol))).find_all(&outside).len();
        let declarations = re_m(&format!(r"^[ \t]*(?:(?:extern|static|const)[ \t]+)*{IDENT}[ \t]+{}[ \t]*;", esc(symbol))).find_all(&outside).len();
        if uses > declarations { continue; }
        let text = cs(&text);
        edits.push(spans.iter().map(|&(s, e)| (s, e, text.clone())).collect());
    }
    let mut all: Vec<Text> = edits.iter().take(LIMIT).map(|one| edit(source, one)).collect();
    if edits.len() > 1 {
        let flat: Vec<Edit> = edits.iter().flatten().cloned().collect();
        all.push(edit(source, &flat));
    }
    let mut out: Vec<(String, Text)> = vec![];
    for t in all {
        let item = (FAMILY.to_string(), t);
        if !out.contains(&item) { out.push(item); }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "double_literal_global.variants" => {
            let words: Vec<(Text, i128)> = if a[4] == "none" {
                vec![]
            } else {
                items(a[4]).iter().map(|p| { let kv = items(p); (text(kv[0]), kv[1].parse().unwrap()) }).collect()
            };
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]), &words);
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod lwc1_tests {
    use super::*;

    #[test]
    fn two_lwc1_through_at_are_one_double() {
        let asm = "lui $at, %hi(D_80092328)\nlwc1 $f19, %lo(D_80092328)($at)\nlwc1 $f18, %lo(D_80092328 + 0x4)($at)\n";
        assert!(double_loads(&cs("D_80092328"), &cs(asm)));
        let single = "lui $at, %hi(D_80092328)\nlwc1 $f19, %lo(D_80092328)($at)\n";
        assert!(!double_loads(&cs("D_80092328"), &cs(single)));
    }
}
