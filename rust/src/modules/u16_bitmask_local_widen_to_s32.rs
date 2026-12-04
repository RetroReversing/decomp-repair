//! Rust-only repair: widen a `u16` local that holds a bitmask value tested with `&` to `s32`.
//!
//! When m2c declares `u16 temp_v0;` for a `u16` field loaded and tested in `if (temp_v0 & MASK)`,
//! IDO 7.1 allocates `$v0` instead of `$t6` (register allocation mismatch on `lhu`/`andi`).
//! Widening `u16 temp_v0;` to `s32 temp_v0;` produces exact 0-score matches on 136+ functions in
//! NBA In The Zone '98 (IDO 7.1).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "u16_bitmask_local_widen_to_s32",
    families: &["u16_bitmask_local_widen_to_s32"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "u16_bitmask_local_widen_to_s32";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);

    let decl_re = re(&format!(r"\bu16\s+({IDENT})\s*;"));
    let mut out = vec![];
    let mut seen = HashSet::new();

    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        if !body_str.contains(&format!("{var} &")) {
            continue;
        }
        let cand = edit(
            source,
            &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("s32 {var};")))],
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
        "u16_bitmask_local_widen_to_s32.variants" => {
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
    fn widens_u16_bitmask_local_to_s32() {
        let src = cs(
            "void func(void *arg0) {\n    u16 temp_v0;\n    temp_v0 = *(u16 *)arg0;\n    if (temp_v0 & 1) {\n        *(s16 *)arg0 = 10;\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert!(to_string(&res[0].1).contains("s32 temp_v0;"));
    }
}
