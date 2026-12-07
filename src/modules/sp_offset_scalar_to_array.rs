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

    // Every `spXX` local bounds its neighbours' gaps, also one already declared as an array
    // (`f32 sp120[3];`) or one whose address is never taken: without them the scalar below an
    // array took the gap of the pair below it (a 48-byte `spF0` under `sp120[3]` became 64).
    let decl_re =
        re(r"(?m)^[ \t]*(M2C_UNK|s32|u32|f32)\s+(sp([0-9A-Fa-f]+))\s*(\[\s*(\d+)\s*\])?\s*;\s*$");
    // (name, offset, type, promote, array length)
    let mut decls: Vec<(String, usize, String, bool, Option<usize>)> = vec![];
    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let ty = to_string(group(clean, &m, 1));
        let var = to_string(group(clean, &m, 2));
        let hex = to_string(group(clean, &m, 3));
        let len = match m.get(10) {
            Some(Some(_)) => to_string(group(clean, &m, 5)).parse::<usize>().ok(),
            _ => None,
        };
        if let Ok(off) = usize::from_str_radix(&hex, 16) {
            let promote = len.is_none() && src.contains(&format!("&{var}"));
            decls.push((var, off, ty, promote, len));
        }
    }
    decls.sort_by_key(|d| d.1);
    decls.dedup_by(|a, b| a.0 == b.0);
    if decls.len() < 2 || !decls.iter().any(|d| d.3) {
        return vec![];
    }

    let mut sizes: Vec<(String, String, usize)> = vec![];
    for i in 0..decls.len() {
        if !decls[i].3 {
            continue;
        }
        let gap = if i + 1 < decls.len() {
            decls[i + 1].1.saturating_sub(decls[i].1)
        } else {
            decls[i].1.saturating_sub(decls[i - 1].1)
        };
        if gap > 4 && gap % 4 == 0 && gap <= 0x200 {
            // A float local stays float (a matrix passed to `f32 *` parameters); the rest keep m2c's word.
            let ty = if decls[i].2 == "f32" { "f32" } else { "s32" };
            sizes.push((decls[i].0.clone(), ty.to_string(), gap / 4));
        }
    }
    if sizes.is_empty() {
        return vec![];
    }

    let mut cand_s = src.clone();
    for (var, elem, cnt) in &sizes {
        for ty in ["M2C_UNK", "s32", "u32", "f32"] {
            let pat = format!("{ty} {var};");
            if cand_s.contains(&pat) {
                cand_s = cand_s.replace(&pat, &format!("{elem} {var}[{cnt}];"));
            }
        }
        cand_s = cand_s.replace(&format!("&{var}"), var);
    }

    let mut candidates = vec![cand_s.clone()];
    // IDO places the first-declared local at the top of the frame, so the highest array's
    // length decides where every local below it lands. One of an odd number of words leaves
    // a padding word that IDO puts below it, not above: the source's array held that word
    // too (`f32 sp120[4]` with three elements read), so offer it one element longer.
    let top = decls.last().unwrap();
    if let Some(len) = top.4 {
        if len % 2 == 1 {
            let pat = format!("{} {}[{}];", top.2, top.0, len);
            if cand_s.contains(&pat) {
                candidates.push(cand_s.replace(&pat, &format!("{} {}[{}];", top.2, top.0, len + 1)));
            }
        }
    }

    let mut out = vec![];
    let mut seen = HashSet::new();
    for cand_s in candidates {
        let cand = cs(&cand_s);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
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

    #[test]
    fn array_neighbour_bounds_the_gap_and_floats_stay_float() {
        // An IDO display loop: three f32 matrices by address under a three-float array.
        let src = cs("void func(void) {\n    f32 sp120[3];\n    f32 spF0;\n    f32 spB0;\n    f32 sp70;\n    f32 v;\n    a(&spB0);\n    b(&spF0);\n    c(&sp70, &spB0);\n    sp120[0] = v;\n}\n");
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 2);
        let got = to_string(&res[0].1);
        assert!(got.contains("f32 spF0[12];"), "{got}");
        assert!(got.contains("f32 spB0[16];"), "{got}");
        assert!(got.contains("f32 sp70[16];"), "{got}");
        assert!(got.contains("f32 sp120[3];"), "{got}");
        assert!(got.contains("c(sp70, spB0);"), "{got}");
        let grown = to_string(&res[1].1);
        assert!(grown.contains("f32 sp120[4];"), "{grown}");
        assert!(grown.contains("f32 spF0[12];"), "{grown}");
    }
}
