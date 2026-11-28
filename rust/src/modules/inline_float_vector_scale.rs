//! inline_float_vector_scale.py: an inline multiply for three adjacent components with the same scale.
//! `variants` returns `None` where the Python raises (`int('010', 0)` in the assembly, or an offset beyond 128 bits).
use super::jutil::*;
use super::scoped_cursor_entry::strip_comments;
use super::{cs, csource, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashSet;

const FAMILY: &str = "inline_float_vector_scale";
const ID: &str = r"[A-Za-z_]\w*";

fn group_re() -> Regex {
    let literal = r"(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF]";
    let float = r"(?:f32|float)";
    let p = format!(
        r"\b(?P<type>{float})\s+(?P<x>{ID})\s*=\s*(?P<first>(?P<array>{ID})\[\s*0\s*\]\s*\*\s*(?P<scale>{literal}))\s*;\s*(?P=type)\s+(?P<y>{ID})\s*=\s*(?P<second>(?P=array)\[\s*1\s*\]\s*\*\s*(?P=scale))\s*;\s*(?P=type)\s+(?P<z>{ID})\s*=\s*(?P<third>(?P=array)\[\s*2\s*\]\s*\*\s*(?P=scale))\s*;"
    );
    rx(&[&cs(&p)], 0)
}

fn load_re() -> Regex {
    rx(&[&cs(r"\blwc1\s+(\$\w+),\s*(0x[\da-fA-F]+|\d+)?\((\$\w+)\)")], 0)
}
fn mul_re() -> Regex {
    rx(&[&cs(r"\bmul\.s\s+(\$\w+),\s*(\$\w+),\s*(\$\w+)")], 0)
}

fn off_of(line: &[char], m: &[Option<usize>]) -> Option<u128> {
    match group(line, m, 2) {
        None => Some(0),
        Some(g) => int0(g),
    }
}

/// `_target_has_vector_scale(asm)`; `None`: Python raises.
fn has_vector_scale(asm: &[char]) -> Option<bool> {
    let stripped = strip_comments(asm);
    let lines = csource::splitlines(&stripped);
    let (load, mul) = (load_re(), mul_re());
    for start in 0..lines.len() {
        let Some(m) = load.search(lines[start], 0) else { continue };
        if off_of(lines[start], &m)? != 0 {
            continue;
        }
        let base = group(lines[start], &m, 3).unwrap().to_vec();
        let mut offsets: Vec<(u128, Vec<char>)> = vec![];
        let mut end = start;
        for e in start..(start + 18).min(lines.len()) {
            end = e;
            if let Some(r) = load.search(lines[e], 0) {
                if group(lines[e], &r, 3).unwrap() == base.as_slice() {
                    let k = off_of(lines[e], &r)?;
                    let reg = group(lines[e], &r, 1).unwrap().to_vec();
                    if let Some(slot) = offsets.iter_mut().find(|(o, _)| *o == k) {
                        slot.1 = reg;
                    } else {
                        offsets.push((k, reg));
                    }
                }
            }
            if offsets.len() >= 3 {
                break;
            }
        }
        let get = |k: u128| offsets.iter().find(|(o, _)| *o == k).map(|(_, r)| r.clone());
        let (Some(r0), Some(r4), Some(r8)) = (get(0), get(4), get(8)) else { continue };
        let distinct: HashSet<&Vec<char>> = [&r0, &r4, &r8].into_iter().collect();
        if distinct.len() != 3 {
            continue;
        }
        let mut products: Vec<(Vec<char>, Vec<char>)> = vec![];
        for line in &lines[start..(end + 4).min(lines.len())] {
            if let Some(p) = mul.search(line, 0) {
                products.push((group(line, &p, 2).unwrap().to_vec(), group(line, &p, 3).unwrap().to_vec()));
            }
        }
        let scales: Vec<HashSet<Vec<char>>> = [&r0, &r4, &r8]
            .iter()
            .map(|reg| {
                products
                    .iter()
                    .filter(|(l, r)| l == *reg || r == *reg)
                    .map(|(l, r)| if l == *reg { r.clone() } else { l.clone() })
                    .collect()
            })
            .collect();
        if scales[0].iter().any(|x| scales[1].contains(x) && scales[2].contains(x)) {
            return Some(true);
        }
    }
    Some(false)
}

/// `variants(source, name, arch, asm, header='')`; `arch` None is not mips.
pub fn variants(source: &[char], name: &[char], arch: Option<&[char]>, asm: &[char], header: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    if arch != Some(cs("mips").as_slice()) {
        return Some(vec![]);
    }
    let Some(span) = csource::find(source, name) else { return Some(vec![]) };
    if !has_vector_scale(asm)? {
        return Some(vec![]);
    }
    let clean = csource::blank(source);
    // `clean.find('{', *span)`: -1 when there is none; then `finditer(clean, -1, end)` starts at 0 and the slice stops one short.
    let opening: isize = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{').map_or(-1, |i| i as isize);
    let re = group_re();
    for hit in finditer(&re, &clean, opening, span.1) {
        let kind = named(&re, &clean, &hit, "type").unwrap();
        let array = named(&re, &clean, &hit, "array").unwrap();
        let head_end = if opening >= 0 { opening as usize } else { clean.len().saturating_sub(1) };
        let check = rx(&[&cs(r"\b"), kind, &cs(r"\s*\*\s*"), array, &cs(r"\b")], 0);
        if check.search(sl(&clean, span.0, head_end), 0).is_none() {
            continue;
        }
        let mut both = clean.clone();
        both.push('\n');
        both.extend_from_slice(header);
        let ident = rx(&[&cs(ID)], 0);
        let used: HashSet<Vec<char>> = ident.find_all(&both).iter().map(|m| both[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        let mut helper = cs("__repair_float_mul");
        while used.contains(&helper) {
            helper.push('_');
        }
        let mut result = source.to_vec();
        for key in ["third", "second", "first"] {
            let (a, b) = named_span(&re, &hit, key).unwrap();
            let seg = &source[a..b];
            let star = seg.iter().position(|&c| c == '*').unwrap();
            let (left, right) = (csource::strip(&seg[..star]), csource::strip(&seg[star + 1..]));
            result = join(&[&result[..a], &helper, &cs("("), left, &cs(", "), right, &cs(")"), &result[b..]]);
        }
        let declaration = join(&[&cs("inline static float "), &helper, &cs("("), kind, &cs(" lhs, "), kind, &cs(" rhs) { return lhs * rhs; }\n\n")]);
        let _ = py_isspace;
        return Some(vec![(cs(FAMILY), join(&[&result[..span.0], &declaration, &result[span.0..]]))]);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "inline_float_vector_scale.variants" => {
            let arch = opt_text(a[2]);
            Some(variants_out(variants(&text(a[0]), &text(a[1]), arch.as_deref(), &text(a[3]), &text(a[4]))))
        }
        _ => None,
    }
}
