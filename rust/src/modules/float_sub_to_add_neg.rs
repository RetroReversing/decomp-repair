//! Rewrite `expr - <float_literal>` into `expr + -<float_literal>` (both
//! globally and per-literal).
//!
//! Under `gcc-2.7.2-kmc -O2 -g`, `x - 8.0f` emits `sub.s` with `+8.0f`,
//! whereas `x + -8.0f` emits `add.s` with `-8.0f` (observed in
//! `func_80009304`, where 4 `sub.s` instructions became `add.s` for an exact
//! match).

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_sub_to_add_neg",
    families: &["float_sub_to_add_neg"],
    needs: &["source", "name"],
    order: 184,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re(r"([A-Za-z0-9_)\]])\s*-\s*(\d+\.\d+[fF]?)");
    let matches: Vec<(usize, usize, String, String)> = finditer(&pat, source, 0, source.len())
        .into_iter()
        .filter_map(|m| {
            let start = m[0]?;
            let end = m[1]?;
            let lhs: String = group(source, &m, 1).iter().collect();
            let lit: String = group(source, &m, 2).iter().collect();
            Some((start, end, lhs, lit))
        })
        .collect();

    if matches.is_empty() {
        return Vec::new();
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();

    // Variant 1: rewrite all occurrences at once
    let mut all_cand = Vec::with_capacity(source.len() + matches.len() * 4);
    let mut cursor = 0usize;
    for &(start, end, ref lhs, ref lit) in &matches {
        all_cand.extend_from_slice(&source[cursor..start]);
        all_cand.extend(format!("{lhs} + -{lit}").chars());
        cursor = end;
    }
    all_cand.extend_from_slice(&source[cursor..]);
    if all_cand != source {
        out.push((cs("float_sub_to_add_neg"), all_cand));
    }

    // Also emit per-occurrence variants when there are multiple (capped at 3)
    if matches.len() > 1 {
        for &(start, end, ref lhs, ref lit) in matches.iter().take(3) {
            let mut cand = Vec::with_capacity(source.len() + 4);
            cand.extend_from_slice(&source[..start]);
            cand.extend(format!("{lhs} + -{lit}").chars());
            cand.extend_from_slice(&source[end..]);
            if cand != source && !out.iter().any(|(_, c)| c == &cand) {
                out.push((cs("float_sub_to_add_neg"), cand));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_sub_to_add_neg.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_float_sub_to_add_neg() {
        let src: Vec<char> = "\
void f(f32 arg2, f32 arg3) {
    g(arg3 - 8.0f);
    h(arg2 - 8.0f);
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("f"));
        assert!(!out.is_empty());
        assert_eq!(out[0].0, cs("float_sub_to_add_neg"));
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("g(arg3 + -8.0f);"));
        assert!(txt.contains("h(arg2 + -8.0f);"));
    }
}
