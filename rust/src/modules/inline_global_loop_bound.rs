//! Rust-only repair: inline a hoisted global loop bound back into `for (i = 0; i < D_...; i++)`.
//!
//! When GCC 2.7.2 compiles `for (i = 0; i < D_80085608; i++)`, it loads `D_80085608` into `$v0`
//! for the entry `blez $v0` guard and copies `move $a1, $v0` for the loop bound. Hoisting
//! `s32 n = D_80085608;` into a local eliminates that `move`, causing a 1-insn diff.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inline_global_loop_bound",
    families: &["inline_global_loop_bound"],
    needs: &["source", "name"],
    order: 93,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inline_global_loop_bound";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `s32 n = D_...;` (or `n = D_...;`) followed by `for (...; i < n; ...)`
    let bind_re = re(&format!(
        r"(?:(?:s32|u32|int)\s+)?({IDENT})\s*=\s*(D_[0-9A-Fa-f]{{8}})\s*;\s*(for\s*\([^;]+;\s*{IDENT}\s*<\s*\1\s*;)"
    ));
    for m in finditer(&bind_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let glob = to_string(group(clean, &m, 2));
        let hdr = to_string(group(clean, &m, 3));
        let new_hdr = hdr.replace(&format!("< {var}"), &format!("< {glob}"));
        if new_hdr != hdr {
            push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&new_hdr))]));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inline_global_loop_bound.variants" => {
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
    fn inlines_hoisted_global_bound_into_for_loop() {
        let src = cs(
            "extern s32 D_80085608;\nvoid func(void) {\n    s32 i;\n    s32 n = D_80085608;\n    for (i = 0; i < n; i++) {}\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("for (i = 0; i < D_80085608; i++)")));
    }
}
