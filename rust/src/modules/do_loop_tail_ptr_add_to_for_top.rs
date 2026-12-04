//! Rust-only repair: rewrite an m2c `do` loop with a top `idx += STEP;` and bottom `ptr = base + idx;`
//! into a clean `for (idx = 0; idx < BOUND; idx += STEP) { ptr = (u8 *)base + idx; ... }`.
//!
//! When m2c lifts a stride-5/stride-N struct-array init loop (`func_8001D268` in A Bug's Life),
//! it emits `idx = 0; ptr = base; do { idx += 5; ... ptr = base + idx; } while (idx < 0x140);`,
//! which causes GCC 2.7.2 / SN-N64 to keep `ptr` in `$v1` instead of recomputing `addu $v0, $a0, $a1`.
//! Rewriting to a `for` loop with `ptr = (u8 *)base + idx;` at the top matches byte-identically.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "do_loop_tail_ptr_add_to_for_top",
    families: &["do_loop_tail_ptr_add_to_for_top"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "do_loop_tail_ptr_add_to_for_top";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*=\s*0\s*;\s*({IDENT})\s*=\s*({IDENT})\s*;\s*do\s*\{{\s*\1\s*\+=\s*([0-9xXa-fA-F]+)\s*;([^}}]*?)\2\s*=\s*\3\s*\+\s*\1\s*;\s*\}}\s*while\s*\(\s*\1\s*<\s*([0-9xXa-fA-F]+)\s*\)\s*;"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let idx = to_string(group(clean, &m, 1));
        let ptr = to_string(group(clean, &m, 2));
        let base = to_string(group(clean, &m, 3));
        let step = to_string(group(clean, &m, 4));
        let body = to_string(group(clean, &m, 5));
        let bound = to_string(group(clean, &m, 6));

        let replacement = format!(
            "for ({idx} = 0; {idx} < {bound}; {idx} += {step}) {{\n        {ptr} = (u8 *){base} + {idx};{body}}}"
        );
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
        "do_loop_tail_ptr_add_to_for_top.variants" => {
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
    fn rewrites_do_loop_tail_ptr_add_to_for_top() {
        let src = cs(
            "void func(void *arg0) {\n    s32 var_a1;\n    void *var_v0;\n    var_a1 = 0;\n    var_v0 = arg0;\n    do {\n        var_a1 += 5;\n        *(s8 *)var_v0 = 1;\n        var_v0 = arg0 + var_a1;\n    } while (var_a1 < 0x140);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("for (var_a1 = 0; var_a1 < 0x140; var_a1 += 5)"));
        assert!(out.contains("var_v0 = (u8 *)arg0 + var_a1;"));
    }
}
