//! Rust-only repair: collapse m2c's expanded `u32 -> f64 -> f32 -> sqrtf` + NaN check into `sqrtf((f32)(u32)arg)`.
//!
//! When a function computes `(s32)sqrtf((f32)arg0)` on a `u32`, m2c expands the unsigned-to-float
//! conversion (`if (arg0 < 0) var_f12 += ...`) and the `sqrt.s` NaN-check fallback (`if (v != v)`).
//! Collapsing the whole body back to `return (s32)sqrtf((f32)(u32)arg0);` matches the original
//! codegen (exact 0-score match on A Bug's Life `func_80008FF4`, 24 instructions).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "u32_to_f32_sqrtf_collapse",
    families: &["u32_to_f32_sqrtf_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "u32_to_f32_sqrtf_collapse";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if !body.contains("sqrtf(") || !body.contains("!= ") {
        return vec![];
    }

    let hdr_start = part.opening.saturating_sub(128);
    let Some(lparen) = (hdr_start..part.opening).find(|&i| clean[i] == '(') else {
        return vec![];
    };
    let param_re = re(&format!(r"\bs32\s+({IDENT})\b"));
    let params = finditer(&param_re, clean, lparen, part.opening);
    if params.len() != 1 {
        return vec![];
    }
    let p = to_string(group(clean, &params[0], 1));
    if !body.contains(&format!("if ({p} < 0)")) {
        return vec![];
    }

    let cand = edit(
        source,
        &[
            (params[0][0].unwrap(), params[0][1].unwrap(), cs(&format!("u32 {p}"))),
            (
                part.opening,
                part.end,
                cs(&format!("{{\n    return (s32)sqrtf((f32){p});\n}}")),
            ),
        ],
    );
    if cand != source {
        vec![(cs(FAMILY), cand)]
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "u32_to_f32_sqrtf_collapse.variants" => {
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
    fn collapses_u32_sqrtf() {
        let src = cs(
            "s32 func(s32 arg0) {\n    f32 v;\n    f64 d = (f64)arg0;\n    if (arg0 < 0) { d += 4294967296.0; }\n    v = sqrtf((f32)d);\n    if (v != v) { v = err(v); }\n    return (s32)v;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("s32 func(u32 arg0)") && s.contains("return (s32)sqrtf((f32)arg0);")
        }));
    }
}
