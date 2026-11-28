//! halfword_pair_word_test.py: a halfword compared with zero, read as the word the target reads (MIPS only).
//! `None` (keep the Python): a literal that does not fit an `i128`, or a decimal literal with a leading zero in a read's
//! operand (Python's `int(text, 0)` raises there).
use super::csource::find;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, py_int, re, slice};
use super::cs;
use std::collections::BTreeSet;

type S = Vec<char>;
const FAMILY: &str = "halfword_pair_word_test";
const LIMIT: usize = 6;

/// `_word_offsets(asm)`; `None` when a value does not fit.
fn word_offsets(asm: &[char]) -> Option<BTreeSet<i128>> {
    let r = re(r"\blw\s+\$\w+,\s*(?:-?)(0x[0-9a-fA-F]+)\(\$\w+\)");
    let mut out = BTreeSet::new();
    for m in r.find_all(asm) {
        out.insert(py_int(group(asm, &m, 1), 16)?);
    }
    Some(out)
}

/// `int(text, 0)`; `None` where Python raises or the value is too large.
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 1 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return py_int(&t[2..], 16);
    }
    if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
        return None;
    }
    py_int(t, 10)
}

/// `variants(source, name, arch='mips', asm='')`.
pub fn variants(source: &[char], name: &[char], arch: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    if arch != cs("mips") || find(source, name).is_none() {
        return Some(vec![]);
    }
    let part = view(source, name);
    let offsets = word_offsets(asm)?;
    let Some(part) = part else { return Some(vec![]) };
    if offsets.is_empty() {
        return Some(vec![]);
    }
    let read_re = re(r"\*\s*(\(\s*\(\s*((?:unsigned\s+short|short|u16|s16))\s*\*\s*\))");
    let number = re(r"\b(0[xX][0-9a-fA-F]+|\d+)\b");
    let tail = re(r"\s*\)*\s*(?:==|!=)\s*0\b(?!\s*[.\w])");
    let mut out: Vec<(S, S)> = vec![];
    for read in finditer(&read_re, &part.clean, part.opening, part.end) {
        let Some(stop) = close(&part.clean, read[2].unwrap(), '(', ')') else { continue };
        let operand = slice(&part.clean, read[1].unwrap(), stop - 1);
        let mut hit = false;
        for m in number.find_all(operand) {
            if offsets.contains(&int0(group(operand, &m, 1))?) {
                hit = true;
            }
        }
        if !hit {
            continue;
        }
        if tail.match_at(slice(&part.clean, stop, part.end), 0).is_none() {
            continue;
        }
        let cand = (cs(FAMILY), edit(source, &[(read[4].unwrap(), read[5].unwrap(), cs("s32"))]));
        out.push(cand);
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut uniq: Vec<(S, S)> = vec![];
    for x in out {
        if !uniq.contains(&x) {
            uniq.push(x);
        }
    }
    Some(uniq)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "halfword_pair_word_test.variants" => {
            let arch = a.get(2).map_or(cs("mips"), |x| text(x));
            let asm = a.get(3).map_or(vec![], |x| text(x));
            let Some(v) = variants(&text(a[0]), &text(a[1]), &arch, &asm) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
