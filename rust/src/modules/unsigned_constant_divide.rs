//! unsigned_constant_divide.py: a division or remainder by a constant that the target computes unsigned, written with `U`.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};

const FAMILY: &str = "unsigned_constant_divide";
const LIMIT: usize = 8;

/// `_sites(source, name)`: the end offsets of constants worth a `U`. `None`: a constant wider than 128 bits (Python's bigints).
fn sites(source: &[char], name: &[char]) -> Option<Vec<usize>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let re = rx(&[&cs(r"(?<![/*])[/%]=?(?![/*])\s*(0[xX][0-9a-fA-F]+|[1-9]\d*)(?![\w.])")], 0);
    let mut out = vec![];
    for hit in finditer(&re, &clean, sp.0, sp.1) {
        let value = int0(grp(&clean, &hit, 1).unwrap()).ok()??;
        if value > 2 && value & (value - 1) != 0 {
            out.push(span(&hit, 1).1);
        }
    }
    Some(out)
}

fn suffixed(source: &[char], ends: &[usize]) -> Vec<char> {
    let mut e = ends.to_vec();
    e.sort_by(|a, b| b.cmp(a));
    let mut s = source.to_vec();
    for end in e { s.insert(end, 'U'); }
    s
}

/// `variants(source, name, asm='')`. `None`: a divisor over 128 bits (Python's bigint decides whether it is a power of two).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let unsigned = rx(&[&cs(r"(?<![\w.])(?:multu|divu)\s+\$")], 0);
    if unsigned.search(asm, 0).is_none() { return Some(vec![]); }
    let sites = sites(source, name)?;
    let mut children = vec![];
    if sites.len() > 1 { children.push(suffixed(source, &sites)); }
    for s in &sites { children.push(suffixed(source, &[*s])); }
    Some(children.into_iter().take(LIMIT).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unsigned_constant_divide.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            Some(variants(&text(a[0]), &text(a[1]), &asm).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
