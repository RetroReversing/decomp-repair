//! Rust-only repair: narrow `return *(s32 *)(...)` / `return *(u32 *)(...)` to match a narrow
//! function return type (`u16`, `s16`, `u8`, `s8`).
//!
//! On big-endian MIPS (IDO 7.1), dereferencing a pointer as `s32 *` and truncating to `u16`
//! emits `lhu $v0, 2($t1)` instead of `lhu $v0, 0($t1)`. Narrowing the pointer cast to `u16 *`
//! produces an exact 0-score match on `func_8021E3D0` in Aero Fighters Assault.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_return_deref_type",
    families: &["narrow_return_deref_type"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_return_deref_type";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fn_name = to_string(name);
    let sig_re = re(&format!(r"\b(u16|s16|u8|s8)\s+{fn_name}\s*\("));
    let Some(sm) = finditer(&sig_re, clean, 0, part.opening).into_iter().next() else {
        return vec![];
    };
    let ret_ty = to_string(group(clean, &sm, 1));

    let ret_re = re(r"return\s+\*\(\s*(?:s32|u32)\s*\*\s*\)");
    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in finditer(&ret_re, clean, part.opening, part.end) {
        let repl = format!("return *({ret_ty} *)");
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_return_deref_type.variants" => {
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
    fn narrows_return_deref_type() {
        let src = cs("u16 func(void *p) {\n    return *(s32 *)(p);\n}\n");
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("return *(u16 *)(p);"));
    }
}
