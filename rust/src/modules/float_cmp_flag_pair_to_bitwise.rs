//! Collapse m2c's paired float-comparison boolean flag idioms back into a
//! single bitwise `&` or `|` condition.
//!
//! When GCC 2.7.2 compiles `if ((a < 0.0f) & (b < 0.0f))` or
//! `if ((a < 0.0f) | (b > c))`, it materialises two 0/1 flags via `bc1t`/`bc1f`
//! and combines them with `and` / `or`. m2c lifts that as:
//! ```c
//! var_a = 1;
//! if (!(cond1)) {
//!     var_a = 0;
//! }
//! var_b = 1;
//! if (!(cond2)) {
//!     var_b = 0;
//! }
//! if (!(var_a & var_b))
//! ```
//! (seen in `func_80017450`, `func_80017620`, `func_80004420`). Collapsing the
//! pair back into `if (!((cond1) & (cond2)))` or `if ((cond1) | (cond2))`
//! restores the original GCC codegen.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_cmp_flag_pair_to_bitwise",
    families: &["float_cmp_flag_pair_to_bitwise"],
    needs: &["source", "name"],
    order: 173,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"([A-Za-z_][A-Za-z0-9_]*)\s*=\s*1;\s*if\s*\(\s*!\(([^;\n{}]+)\)\s*\)\s*\{\s*\1\s*=\s*0;\s*\}\s*([A-Za-z_][A-Za-z0-9_]*)\s*=\s*1;\s*if\s*\(\s*!\(([^;\n{}]+)\)\s*\)\s*\{\s*\3\s*=\s*0;\s*\}\s*(?:[A-Za-z_][A-Za-z0-9_]*\s*=\s*0;\s*)?if\s*\(\s*(!?)\(\s*\1\s*([&|])\s*\3\s*\)(?:\s*!=\s*0)?\s*\)",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for m in &matches {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        let cond1: String = group(source, m, 2).iter().collect();
        let cond2: String = group(source, m, 4).iter().collect();
        let neg: String = group(source, m, 5).iter().collect();
        let op: String = group(source, m, 6).iter().collect();
        patched.extend_from_slice(&source[cursor..s]);
        let repl = if neg == "!" {
            format!("if (!((({}) {} ({}))))", cond1.trim(), op, cond2.trim())
        } else {
            format!("if (({}) {} ({}))", cond1.trim(), op, cond2.trim())
        };
        patched.extend_from_slice(&cs(&repl));
        cursor = e;
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched == source {
        return vec![];
    }
    vec![(cs("float_cmp_flag_pair_to_bitwise"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cmp_flag_pair_to_bitwise.variants" => {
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
    fn collapses_paired_float_cmp_flags_to_bitwise_and() {
        let src = cs(
            "s32 f(f32 a, f32 b) {\n    var_v0 = 1;\n    if (!(a < 0.0f)) {\n        var_v0 = 0;\n    }\n    var_v1 = 1;\n    if (!(b < 0.0f)) {\n        var_v1 = 0;\n    }\n    if (!(var_v0 & var_v1)) {\n        return 1;\n    }\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("if (!(((a < 0.0f) & (b < 0.0f))))"));
    }

    #[test]
    fn collapses_paired_float_cmp_flags_to_bitwise_or() {
        let src = cs(
            "s32 f(f32 a, f32 b) {\n    var_v0 = 1;\n    if (!(a < 0.0f)) {\n        var_v0 = 0;\n    }\n    var_v1 = 1;\n    if (!(b > 1.0f)) {\n        var_v1 = 0;\n    }\n    if ((var_v0 | var_v1) != 0) {\n        return 0;\n    }\n    return 1;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("if ((a < 0.0f) | (b > 1.0f))"));
    }
}
