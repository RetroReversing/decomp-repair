//! permuter_focus_lines.py: `line_map` and `lines_in_unit` (the text-alignment half). `line_spans`, `Focus` and `install`
//! walk pycparser nodes and decomp-permuter's randomizer module: they stay in the Python (`ni`, domain: pycparser trees).
use super::difflib::Matcher;
use super::{cs, rx};
use crate::scan::py_isspace;

fn entries(text: &[char]) -> Vec<(usize, Vec<char>)> {
    let noise = rx(&[&cs(r"\s+")], 0);
    let mut out = vec![];
    for (n, line) in text.split(|c| *c == '\n').enumerate() {
        if line.iter().all(|c| py_isspace(*c)) { continue; }
        let mut s = vec![];
        let mut last = 0;
        for c in noise.find_all(line) {
            s.extend_from_slice(&line[last..c[0].unwrap()]);
            last = c[1].unwrap();
        }
        s.extend_from_slice(&line[last..]);
        out.push((n + 1, s));
    }
    out
}

/// {line of `original`: line of `final`}, as sorted pairs.
pub fn line_map(original: &[char], fin: &[char]) -> Vec<(usize, usize)> {
    let before = entries(original);
    let after = entries(fin);
    let a: Vec<&Vec<char>> = before.iter().map(|e| &e.1).collect();
    let b: Vec<&Vec<char>> = after.iter().map(|e| &e.1).collect();
    let m = Matcher::new(&a, &b);
    let mut found: Vec<(usize, usize)> = vec![];
    for (tag, i1, i2, j1, j2) in m.opcodes() {
        if tag == "equal" || (tag == "replace" && i2 - i1 == j2 - j1) {
            for o in 0..i2 - i1 {
                found.push((before[i1 + o].0, after[j1 + o].0));
            }
        }
    }
    found.sort();
    found
}

/// The unit's line numbers for the focus lines, sorted.
pub fn lines_in_unit(focus: &[isize], original: &[char], fin: &[char], seam: isize) -> Vec<isize> {
    let map = line_map(original, fin);
    let mut out: Vec<isize> = vec![];
    for &l in focus {
        if l < 0 { continue; }
        if let Ok(k) = map.binary_search_by_key(&(l as usize), |p| p.0) {
            out.push(seam + map[k].1 as isize);
        }
    }
    out.sort();
    out.dedup();
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "permuter_focus_lines.lines_in_unit" => {
            let focus: Vec<isize> = items(a[0]).iter().map(|x| int(x)).collect();
            let r = lines_in_unit(&focus, &text(a[1]), &text(a[2]), int(a[3]));
            Some(list(&r, |x| x.to_string()))
        }
        _ => None,
    }
}
