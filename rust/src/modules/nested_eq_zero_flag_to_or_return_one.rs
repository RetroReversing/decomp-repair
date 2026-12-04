//! Rust-only repair: rewrite m2c's nested `var = 1; if (A == 0) { var = 1; if (B == 0) { var = 0; } } return var;`
//! into `if (A != 0 || B != 0) { return 1; } return 0;`.
//!
//! When m2c lifts a short-circuit boolean return (`func_800305E4` in A Bug's Life), the `var = 1`
//! local causes GCC 2.7.2 / SN-N64 to emit `sltu $v0, $zero, $v0` instead of branching to `return 1`.
//! Rewriting to `if (A != 0 || B != 0) { return 1; } return 0;` produces an exact 0-score match.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_eq_zero_flag_to_or_return_one",
    families: &["nested_eq_zero_flag_to_or_return_one"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nested_eq_zero_flag_to_or_return_one";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*=\s*1\s*;\s*if\s*\(\s*({IDENT})\s*==\s*0\s*\)\s*\{{\s*\1\s*=\s*1\s*;\s*if\s*\(\s*({IDENT})\s*==\s*0\s*\)\s*\{{\s*\1\s*=\s*0\s*;\s*\}}\s*\}}\s*return\s+\1\s*;"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let a = to_string(group(clean, &m, 2));
        let b = to_string(group(clean, &m, 3));
        let replacement = format!("if ({a} != 0 || {b} != 0) {{\n        return 1;\n    }}\n    return 0;");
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
        "nested_eq_zero_flag_to_or_return_one.variants" => {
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
    fn rewrites_nested_eq_zero_flag_to_or_return_one() {
        let src = cs(
            "s32 func(s32 a, s32 b) {\n    s16 var_v0;\n    var_v0 = 1;\n    if (a == 0) {\n        var_v0 = 1;\n        if (b == 0) {\n            var_v0 = 0;\n        }\n    }\n    return var_v0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("if (a != 0 || b != 0)"));
        assert!(out.contains("return 1;"));
    }
}
