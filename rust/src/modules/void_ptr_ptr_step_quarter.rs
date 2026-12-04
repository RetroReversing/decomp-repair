//! Rust-only repair: divide a `+= 4` byte-stride step on a `T **` (or `void **`) local by 4 (`+= 1`).
//!
//! When m2c types a word-pointer cursor as `void **var_a0` and emits `var_a0 += 4;`, C pointer
//! arithmetic scales by `sizeof(void *)` = 4 (`addiu $a0, $a0, 0x10` instead of `4`). Replacing
//! `var_a0 += 4;` with `var_a0 += 1;` fixes it (exact 0-score match on 19 `func_80000400_raw_slot_*`
//! functions in A Bug's Life).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_ptr_ptr_step_quarter",
    families: &["void_ptr_ptr_step_quarter"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_ptr_ptr_step_quarter";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let decl_re = re(&format!(r"\b(?:void|s32|u32|M2C_UNK)\s*\*\*\s*({IDENT})\s*;"));
    let mut ptr_ptrs = std::collections::HashSet::new();
    for m in finditer(&decl_re, clean, part.opening, part.end) {
        ptr_ptrs.insert(to_string(group(clean, &m, 1)));
    }
    if ptr_ptrs.is_empty() {
        return vec![];
    }

    let step_re = re(&format!(r"\b({IDENT})\s*\+=\s*4\s*;"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for m in finditer(&step_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        if !ptr_ptrs.contains(&var) {
            continue;
        }
        let cand = edit(
            source,
            &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("{var} += 1;")))],
        );
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_ptr_ptr_step_quarter.variants" => {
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
    fn quarters_void_ptr_ptr_step() {
        let src = cs(
            "void func(void **p) {\n    void **var_a0;\n    var_a0 = p;\n    do {\n        var_a0 += 4;\n    } while (var_a0 != 0);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("var_a0 += 1;")));
    }
}
