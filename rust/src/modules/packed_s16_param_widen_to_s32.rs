//! Rust-only repair: widen `s16` parameters that are right-shifted by `0x10`/`16` to `s32`.
//!
//! When a function takes packed `(s16 y, s16 x)` pairs in 32-bit registers and m2c types them
//! `s16`, `arg >> 0x10` compiles to `sra 31` (sign-bit fill) instead of extracting the upper 16
//! bits. Widening such parameters to `s32` (and casting unshifted uses to `(s16)arg`) restores
//! the original code (exact 0-score match on A Bug's Life `func_80063BA0`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "packed_s16_param_widen_to_s32",
    families: &["packed_s16_param_widen_to_s32"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "packed_s16_param_widen_to_s32";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let hdr_start = part.opening.saturating_sub(256);
    let body = to_string(&clean[part.opening..part.end]);

    let param_re = re(&format!(r"\bs16\s+({IDENT})\b"));
    let mut widen_params = vec![];
    for m in finditer(&param_re, clean, hdr_start, part.opening) {
        let p = to_string(group(clean, &m, 1));
        if body.contains(&format!("{p} >> 0x10")) || body.contains(&format!("{p} >> 16")) {
            widen_params.push((m[0].unwrap(), m[1].unwrap(), p));
        }
    }
    if widen_params.is_empty() {
        return vec![];
    }

    let mut edits = vec![];
    for (s, e, p) in &widen_params {
        edits.push((*s, *e, cs(&format!("s32 {p}"))));
    }
    // Cast unshifted uses in body to `(s16)p`
    for (_, _, p) in &widen_params {
        let use_re = re(&format!(r"\b{p}\b"));
        for um in finditer(&use_re, clean, part.opening, part.end) {
            let us = um[0].unwrap();
            let ue = um[1].unwrap();
            let after = to_string(&clean[ue..(ue + 10).min(part.end)]);
            if after.trim_start().starts_with(">>") {
                continue;
            }
            edits.push((us, ue, cs(&format!("(s16){p}"))));
        }
    }

    let cand = edit(source, &edits);
    if cand != source {
        vec![(cs(FAMILY), cand)]
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_s16_param_widen_to_s32.variants" => {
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
    fn widens_packed_s16_params() {
        let src = cs(
            "s32 func(s16 arg0, s16 arg1) {\n    return (arg0 >> 0x10) + (arg0 - arg1);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_string(t);
            s.contains("s32 func(s32 arg0, s16 arg1)") && s.contains("((s16)arg0 - arg1)")
        }));
    }
}
