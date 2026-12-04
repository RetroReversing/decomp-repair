//! Rust-only repair: promote multiple address-taken `spXX` scalar locals to fixed-size
//! `s32` arrays sized by the gap between their hex stack offsets.
//!
//! Under IDO 7.1 `-O2`, m2c emits `M2C_UNK sp68; M2C_UNK sp28;` (or `s32 sp68; s32 sp28;`)
//! for stack-allocated matrices/structs passed by pointer (`&sp68`, `&sp28`). Promoting
//! each scalar to `s32 spXX[gap / 4];` and replacing `&spXX` with `spXX` recovers the exact
//! stack frame (6 exact 0-score matches in Aero Fighters Assault: `func_803173C4`,
//! `func_80317500`, `func_80317E40`, `func_80318100`, `func_80318490`, `func_80318544`).
use std::collections::HashSet;

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sp_offset_scalar_to_array",
    families: &["sp_offset_scalar_to_array"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sp_offset_scalar_to_array";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let src = to_string(source);

    let decl_re = re(r"(?m)^[ \t]*(?:M2C_UNK|s32|u32|f32)\s+(sp([0-9A-Fa-f]+))\s*;\s*$");
    let mut decls: Vec<(String, usize)> = vec![];
    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let hex = to_string(group(clean, &m, 2));
        if let Ok(off) = usize::from_str_radix(&hex, 16) {
            if src.contains(&format!("&{var}")) {
                decls.push((var, off));
            }
        }
    }
    if decls.len() < 2 {
        return vec![];
    }
    decls.sort_by_key(|(_, off)| *off);
    decls.dedup_by(|a, b| a.0 == b.0);
    if decls.len() < 2 {
        return vec![];
    }

    let mut sizes: Vec<(String, usize)> = vec![];
    for i in 0..decls.len() {
        let gap = if i + 1 < decls.len() {
            decls[i + 1].1.saturating_sub(decls[i].1)
        } else {
            decls[i].1.saturating_sub(decls[i - 1].1)
        };
        if gap > 4 && gap % 4 == 0 && gap <= 0x200 {
            sizes.push((decls[i].0.clone(), gap / 4));
        }
    }
    if sizes.is_empty() {
        return vec![];
    }

    let mut cand_s = src.clone();
    for (var, cnt) in &sizes {
        for ty in ["M2C_UNK", "s32", "u32", "f32"] {
            let pat = format!("{ty} {var};");
            if cand_s.contains(&pat) {
                cand_s = cand_s.replace(&pat, &format!("s32 {var}[{cnt}];"));
            }
        }
        cand_s = cand_s.replace(&format!("&{var}"), var);
    }

    let mut out = vec![];
    let mut seen = HashSet::new();
    let cand = cs(&cand_s);
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sp_offset_scalar_to_array.variants" => {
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
    fn promotes_sp_scalars_to_arrays_from_offset_gap() {
        let src = cs(
            "void func(void *arg0) {\n    M2C_UNK sp68;\n    M2C_UNK sp28;\n    foo(&sp68, &sp28);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let got = to_string(&res[0].1);
        assert!(got.contains("s32 sp68[16];"));
        assert!(got.contains("s32 sp28[16];"));
        assert!(got.contains("foo(sp68, sp28);"));
    }
}
