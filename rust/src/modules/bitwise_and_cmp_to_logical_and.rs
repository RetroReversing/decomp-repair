//! Rust-only repair: rewrite `expr & MASK & (cmp)` to `(expr & MASK) && (cmp)`.
//!
//! When an earlier repair combines a bitmask test `D_801D87CA & 0xF000` with a boolean comparison
//! `(var_s1 < temp_s2)` using bitwise `&` instead of logical `&&` (`func_800652B0` in A Bug's Life),
//! the result is always 0 when `MASK` has bit 0 clear. Replacing `& (` with `) && (` restores the
//! intended short-circuit logical condition.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bitwise_and_cmp_to_logical_and",
    families: &["bitwise_and_cmp_to_logical_and"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bitwise_and_cmp_to_logical_and";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*&\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*&\s*\(([^()]*?(?:<=|>=|==|!=|<|>)[^()]*?)\)"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let lhs = to_string(group(clean, &m, 1));
        let mask = to_string(group(clean, &m, 2));
        let cmp = to_string(group(clean, &m, 3));
        let replacement = format!("(({lhs} & {mask}) && ({cmp}))");
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&replacement))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bitwise_and_cmp_to_logical_and.variants" => {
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
    fn rewrites_bitwise_and_cmp_to_logical_and() {
        let src = cs(
            "void func(s32 a, s32 b) {\n    s32 t = D_801D87CA & 0xF000 & (a < b);\n    if (t) {}\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("((D_801D87CA & 0xF000) && (a < b))"));
    }
}
