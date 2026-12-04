//! Rust-only repair: hoist `-(cond)` (`-1`/`0` mask) before a fixed-count `u32`
//! array fill loop.
//!
//! Matches `func_800257F0` where `s32 val = -(arg1 == 1);` precedes
//! `for (i = 0; i < 0x140; i++) { D_800BED00[i] = val; }`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bool_neg_mask_fill_loop",
    families: &["bool_neg_mask_fill_loop"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bool_neg_mask_fill_loop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__mask_val") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `var = (expr == 1) ? -1 : 0;` or `var = -((expr) == 1);`
    let pat = re(&format!(
        r"({IDENT})\s*=\s*\(([^\n;]+?)\s*==\s*1\)\s*\?\s*-1\s*:\s*0\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let expr = to_string(group(clean, &m, 2));
        let repl = cs(&format!(
            "{{ s32 __mask_val = -(({expr}) == 1); {var} = __mask_val; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bool_neg_mask_fill_loop.variants" => {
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
    fn rewrites_ternary_neg_mask() {
        let src = cs(
            "void func(u8 arg1) {\n    s32 val;\n    val = (arg1 == 1) ? -1 : 0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("s32 __mask_val = -((arg1) == 1);")));
    }
}
