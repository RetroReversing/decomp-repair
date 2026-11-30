//! Rust-only repair: change an extern callee's `u32` return type to `s32` when its return value
//! is divided by a constant (`/ N` or `>> N`).
//!
//! When m2c types a callee as `u32 func_X();` and the body computes `func_X(...) / 4`, GCC emits
//! unsigned `srl $v0, $v0, 2` instead of signed `bltzl; addiu 3; sra 2`. Changing `u32 func_X`
//! to `s32 func_X` produces an exact 0-score match on `func_8002D058` (166 insns) in A Bug's Life.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "u32_callee_ret_to_s32_for_div",
    families: &["u32_callee_ret_to_s32_for_div"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "u32_callee_ret_to_s32_for_div";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);

    let decl_re = re(&format!(r"\bu32\s+({IDENT})\s*\("));
    let mut out = vec![];
    let mut seen = HashSet::new();

    for m in finditer(&decl_re, clean, 0, part.opening) {
        let callee = to_string(group(clean, &m, 1));
        if callee == to_string(name) {
            continue;
        }
        if !body_str.contains(&format!("{callee}(")) || !body_str.contains(" / ") {
            continue;
        }
        let s = m[0].unwrap();
        let cand = edit(source, &[(s, s + 3, cs("s32"))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u32_callee_ret_to_s32_for_div.variants" => {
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
    fn changes_u32_callee_ret_to_s32() {
        let src = cs("u32 callee();\ns32 func(void) {\n    return (s32)(callee(1) / 4);\n}\n");
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("s32 callee();"));
    }
}
