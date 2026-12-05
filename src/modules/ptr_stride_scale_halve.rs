//! Rust-only repair: halve an even byte-stride multiplier when adding to a `u16 *`/`s16 *` global.
//!
//! When m2c computes `temp = expr * 6;` (byte stride) and adds it to `&D_...` where `D_...` is
//! `extern u16`/`s16` (element size 2), C pointer arithmetic scales by 2 again (giving `* 12` /
//! `sll 2` instead of `* 6` / `sll 1`). Halving the multiplier (`* 6` -> `* 3`) fixes it
//! (exact 0-score match on A Bug's Life `func_80019B48`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ptr_stride_scale_halve",
    families: &["ptr_stride_scale_halve"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ptr_stride_scale_halve";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let mut halfword_syms = std::collections::HashSet::new();
    let sym_re = re(&format!(r"extern\s+(?:u16|s16)\s+({IDENT})\s*;"));
    for m in finditer(&sym_re, clean, 0, part.opening) {
        halfword_syms.insert(to_string(group(clean, &m, 1)));
    }
    if halfword_syms.is_empty() {
        return vec![];
    }

    let mul_re = re(&format!(r"({IDENT})\s*=\s*([^;\n]+)\*\s*([0-9]+)\s*;"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();

    for m in finditer(&mul_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let lhs = to_string(group(clean, &m, 2));
        let Ok(k) = to_string(group(clean, &m, 3)).parse::<usize>() else {
            continue;
        };
        if k < 2 || k % 2 != 0 {
            continue;
        }
        // Check if `&SYM + var` appears in the body for any halfword global SYM
        let body = to_string(&clean[part.opening..part.end]);
        let used = halfword_syms
            .iter()
            .any(|sym| body.contains(&format!("&{sym} + {var}")));
        if !used {
            continue;
        }
        let half = k / 2;
        let cand = edit(
            source,
            &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("{var} = {lhs}* {half};")))],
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
        "ptr_stride_scale_halve.variants" => {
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
    fn halves_byte_stride_for_u16_ptr_arith() {
        let src = cs(
            "extern u16 D_1;\nvoid func(s32 a) {\n    s32 t;\n    t = (a & 0x7F) * 6;\n    if (*(&D_1 + t)) {}\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("t = (a & 0x7F) * 3;")));
    }
}
