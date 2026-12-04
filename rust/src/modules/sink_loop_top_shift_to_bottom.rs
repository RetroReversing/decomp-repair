//! Rust-only repair: sink a loop-top right-shift (`v = (s16) (v >> N);` or `v >>= N;`)
//! down to the loop's bottom increment block.
//!
//! When m2c lifts a nibble/bit-scanning loop (e.g. `func_8001BE70` in A Bug's Life), it can place
//! `var_a0 = (s16) (var_a0 >> 4);` at the top of `for (;;)` before `if (!(var_a0 & 0xF))` instead
//! of at the bottom alongside `var_v1 += 1;`, causing the shift instruction to appear before the
//! loop branch. Sinking `var_a0 >>= 4;` to just before the bottom increment matches GCC's codegen.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sink_loop_top_shift_to_bottom",
    families: &["sink_loop_top_shift_to_bottom"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sink_loop_top_shift_to_bottom";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"(for\s*\(\s*;\s*;\s*\)\s*\{{\s*)({IDENT})\s*=\s*(?:\(\s*(?:s16|u16|s32|u32|s8|u8)\s*\)\s*)?\(\s*({IDENT})\s*>>\s*([0-9xXa-fA-F]+)\s*\)\s*;(\s*if\s*\([^;\{{\}}]*\)\s*\{{[^}}]*\}}\s*)({IDENT}\s*\+=\s*1\s*;)"
    ));

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let head = to_string(group(clean, &m, 1));
        let lhs = to_string(group(clean, &m, 2));
        let rhs = to_string(group(clean, &m, 3));
        if lhs != rhs {
            continue;
        }
        let sh = to_string(group(clean, &m, 4));
        let mid = to_string(group(clean, &m, 5));
        let inc = to_string(group(clean, &m, 6));

        let replacement = format!("{head}{mid}{lhs} >>= {sh};\n        {inc}");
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
        "sink_loop_top_shift_to_bottom.variants" => {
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
    fn sinks_loop_top_shift_to_bottom() {
        let src = cs(
            "void func(s32 arg0) {\n    s32 var_a0 = arg0;\n    s32 var_v1 = 0;\n    for (;;) {\n        var_a0 = (s16) (var_a0 >> 4);\n        if (!(var_a0 & 0xF)) {\n            return;\n        }\n        var_v1 += 1;\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("var_a0 >>= 4;") && !to_string(t).contains("(s16) (var_a0 >> 4)")));
    }
}
