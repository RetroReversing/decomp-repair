//! Rust-only repair: rewrite `return 0;` to `return var;` when `var` is initialized to `0`.
//!
//! When a function initializes a return local `var_s0 = 0;` at entry and early-returns `return 0;`,
//! GCC emits `move $v0, $zero` instead of `move $v0, $s0`. Returning `var_s0` restores `move $v0, $s0`
//! (improves A Bug's Life `func_80019998` from score 35 to 20).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "return_zero_to_zero_local",
    families: &["return_zero_to_zero_local"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "return_zero_to_zero_local";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let init_re = re(&format!(r"\b({IDENT})\s*=\s*0\s*;"));
    let ret0_re = re(r"\breturn\s+0\s*;");

    let ret0s = finditer(&ret0_re, clean, part.opening, part.end);
    if ret0s.is_empty() {
        return vec![];
    }

    let mut zero_vars = vec![];
    let mut seen_vars = std::collections::HashSet::new();
    for m in finditer(&init_re, clean, part.opening, part.end) {
        let v = to_string(group(clean, &m, 1));
        if seen_vars.insert(v.clone()) {
            zero_vars.push(v);
        }
    }

    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    for v in zero_vars {
        let edits: Vec<_> = ret0s
            .iter()
            .map(|rm| (rm[0].unwrap(), rm[1].unwrap(), cs(&format!("return {v};"))))
            .collect();
        let cand = edit(source, &edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "return_zero_to_zero_local.variants" => {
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
    fn rewrites_return_zero_to_zero_local() {
        let src = cs(
            "s32 func(s32 a) {\n    s32 var_s0;\n    var_s0 = 0;\n    if (a) { return 0; }\n    return var_s0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("if (a) { return var_s0; }")));
    }
}
