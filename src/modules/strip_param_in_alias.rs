//! Rust-only repair: strip a redundant `argN_in` -> `argN` parameter alias introduced by earlier
//! repair passes.
//!
//! When a candidate has `void func(void *arg0_in, ...) { void *arg0; ... arg0 = arg0_in; ... }`,
//! GCC 2.7.2 / SN-N64 can delay `move $s0, $a0` and reorder prologue saves. Removing the `_in`
//! parameter alias and using `arg0` directly produces exact 0-score matches on `func_800161A8`
//! and `func_800162E4` in A Bug's Life.
use std::collections::HashSet;

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "strip_param_in_alias",
    families: &["strip_param_in_alias"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "strip_param_in_alias";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let param_in_re = re(r"\b(arg\d+)_in\b");
    let mut args = vec![];
    let mut seen_args = HashSet::new();
    for m in finditer(&param_in_re, clean, 0, part.end) {
        let a = to_string(group(clean, &m, 1));
        if seen_args.insert(a.clone()) {
            args.push(a);
        }
    }
    if args.is_empty() {
        return vec![];
    }

    let src_str = to_string(source);
    let mut out = vec![];
    let mut seen = HashSet::new();

    for arg in args {
        let assign_pat = format!("{arg} = {arg}_in;");
        if !src_str.contains(&assign_pat) {
            continue;
        }
        let mut lines: Vec<String> = Vec::new();
        let decl_suffix = format!(" {arg};");
        let decl_ptr_suffix = format!("*{arg};");
        for line in src_str.lines() {
            let trimmed = line.trim();
            if trimmed == assign_pat {
                continue;
            }
            if (trimmed.ends_with(&decl_suffix) || trimmed.ends_with(&decl_ptr_suffix))
                && !trimmed.contains('=')
                && !trimmed.contains('(')
            {
                continue;
            }
            lines.push(line.replace(&format!("{arg}_in"), &arg));
        }
        let mut rebuilt = lines.join("\n");
        if src_str.ends_with('\n') {
            rebuilt.push('\n');
        }
        let cand = cs(&rebuilt);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strip_param_in_alias.variants" => {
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
    fn strips_param_in_alias() {
        let src = cs(
            "void func(void *arg0_in, void *arg1) {\n    void *arg0;\n    s32 x = *(s32 *)arg0_in;\n    arg0 = arg0_in;\n    *(s32 *)arg1 = x + *(s32 *)arg0;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("void func(void *arg0, void *arg1)"));
        assert!(!out.contains("arg0_in"));
        assert!(!out.contains("void *arg0;"));
    }
}
