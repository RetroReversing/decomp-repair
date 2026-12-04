//! Rust-only repair: drop redundant `(f32)` conversion from `s32` reads when target has no `cvt.s.w`.
//!
//! Inverse of `lwc1_cvt_int_table_load`: when candidate emits an unwanted `cvt.s.w` because a float
//! field/memory location was typed as `s32` and cast to `(f32)`, rewrite `(f32)*(s32 *)` /
//! `(f32)M2C_FIELD(..., s32 *, off)` to `*(f32 *)` / `M2C_FIELD(..., f32 *, off)`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "redundant_cvt_s_w_drop",
    families: &["redundant_cvt_s_w_drop"],
    needs: &["source", "name", "asm"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "redundant_cvt_s_w_drop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let asm_str = to_string(asm);
    if !asm_str.is_empty() && asm_str.contains("cvt.s.w") {
        return vec![];
    }
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. `(f32) *(s32 *)` -> `*(f32 *)`
    let cast_deref_re = re(r"\(\s*f32\s*\)\s*\*\s*\(\s*(?:s32|u32|int)\s*\*\s*\)");
    for m in finditer(&cast_deref_re, clean, part.opening, part.end) {
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs("*(f32 *)"))]));
    }

    // 2. `(f32) M2C_FIELD(base, s32 *, off)` -> `M2C_FIELD(base, f32 *, off)`
    let cast_mf_re = re(r"\(\s*f32\s*\)\s*M2C_FIELD\(([^,]+),\s*(?:s32|u32|int)\s*\*,\s*([^)]+)\)");
    for m in finditer(&cast_mf_re, clean, part.opening, part.end) {
        let base = to_string(group(clean, &m, 1));
        let off = to_string(group(clean, &m, 2));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("M2C_FIELD({base}, f32 *, {off})")))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "redundant_cvt_s_w_drop.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_redundant_f32_cast_on_s32_field() {
        let src = cs("f32 func(void *a) {\n    return (f32) M2C_FIELD(a, s32 *, 0x10);\n}\n");
        let asm = cs("lwc1 $f0, 0x10($a0)\njr $ra\nnop\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(_, t)| to_string(t).contains("M2C_FIELD(a, f32 *, 0x10)")));
    }
}
