//! Rust-only repair: rewrite `break;` inside a `void` function's `switch` case to `return;`.
//!
//! Under IDO 7.1 `-O2`, a `switch` case in a `void` function ending with `break;`
//! jumps to the switch exit epilogue, whereas `return;` can jump to a shared return
//! block at a different branch target (exact 0-score match on `func_8022BA94` in
//! Aero Fighters Assault).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::goto_arm_tail_inline::{jump_target, next_after, Next};
use super::pattern_repairs::{close, finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "switch_case_break_to_return",
    families: &["switch_case_break_to_return"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "switch_case_break_to_return";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fn_name = to_string(name);
    let sig_re = re(&format!(r"\bvoid\s+{fn_name}\s*\("));
    if finditer(&sig_re, clean, 0, part.opening).is_empty() {
        return vec![];
    }
    let switch_re = re(r"\bswitch\s*\(");
    if finditer(&switch_re, clean, part.opening, part.end).is_empty() {
        return vec![];
    }

    let brk_re = re(r"\bbreak;");
    // `return;` is the same program only for a `break` of a switch with nothing left to run after it
    let last = |at: usize| {
        let Some(opener) = jump_target(clean, &part, at, true) else { return false };
        let head = &clean[part.opening..opener];
        let switch = re(r"\bswitch\s*\([^{};]*\)\s*$").search(head, 0).is_some();
        switch && close(clean, opener, '{', '}').is_some_and(|end| next_after(clean, &part, end) == Some(Next::FunctionEnd))
    };
    let mut matches = finditer(&brk_re, clean, part.opening, part.end);
    matches.retain(|m| m[0].is_some_and(last));
    if matches.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in &matches {
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs("return;"))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    if matches.len() > 1 {
        let edits: Vec<_> = matches
            .iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap(), cs("return;")))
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
        "switch_case_break_to_return.variants" => {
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
    fn rewrites_switch_break_to_return_in_void_fn() {
        let src = cs("void func(s32 a) {\n    switch (a) {\n        case 1: break;\n    }\n}\n");
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("case 1: return;"));
    }

    #[test]
    fn skips_non_void_fn() {
        let src = cs("s32 func(s32 a) {\n    switch (a) {\n        case 1: break;\n    }\n    return 0;\n}\n");
        assert!(variants(&src, &cs("func")).is_empty());
    }
    #[test]
    fn keeps_a_break_that_code_follows() {
        let src = cs("void func(s32 a) {\n    switch (a) {\n        case 1: break;\n    }\n    g(a);\n}\n");
        assert!(variants(&src, &cs("func")).is_empty());
    }

}
