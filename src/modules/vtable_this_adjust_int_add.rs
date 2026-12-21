//! Rust-only repair: rewrite a C++ cfront/edgcpfe vtable `this`-adjustment pointer add
//! (`M2C_FIELD(vt, s16 *, OFF) + (s8 *)arg0`, `(s8 *)arg0 + M2C_FIELD(vt, s16 *, OFF)`, or
//! raw `*(s16 *)(vt + OFF) + ptr` / `ptr + *(s16 *)(vt + OFF)`) as an explicit integer sum cast
//! back to the pointer type (`(void *)((s32)M2C_FIELD(vt, s16 *, OFF) + (s32)arg0)` or
//! `(s8 *)((s32)*(s16 *)(vt + OFF) + (s32)ptr)`).
//!
//! ```text
//! M2C_FIELD(v, F, 0x64)(M2C_FIELD(v, s16 *, 0x60) + (s8 *)arg0, sp58);
//!   ->
//! M2C_FIELD(v, F, 0x64)((void *)((s32)M2C_FIELD(v, s16 *, 0x60) + (s32)arg0), sp58);
//!
//! (*(f32 (**)(s8 *))(vt + 0x3C))(*(s16 *)(vt + 0x38) + obj);
//!   ->
//! (*(f32 (**)(s8 *))(vt + 0x3C))((s8 *)((s32)*(s16 *)(vt + 0x38) + (s32)obj));
//! ```
//!
//! Why (N64 `ido-7.1-ncc -O2 -mips2 -G 0 -non_shared -Wab,-r4300_mul`, `func_80288040` and
//! `func_8028B7F0` in Aero Fighters Assault: 20 -> 0 and 15 -> 0 under `ido-7.1-ncc`):
//! Under IDO 7.1's C++ frontend (`edgcpfe` / `ido-7.1-ncc`), pointer addition `off + (s8 *)ptr` is
//! normalised with the pointer operand first (`addu $a0, $s0, $t6`), whereas the target virtual
//! call thunk emits `addu $a0, $t6, $s0` with the `s16` offset first. Performing the sum on `(s32)`
//! operands preserves the written operand order (`offset + this`) and casts back to `void *` (or
//! the declared byte-pointer type for raw derefs so C++ `edgcpfe` accepts `s8 *` parameters).
use std::collections::HashMap;

use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, IDENT};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "vtable_this_adjust_int_add",
    families: &[
        "vtable_this_adjust_int_add",
        "vtable_this_adjust_int_add_all",
    ],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "vtable_this_adjust_int_add";
const FAMILY_ALL: &str = "vtable_this_adjust_int_add_all";
const LIMIT: usize = 6;

type Edit = (usize, usize, Vec<char>);

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_from = part.opening + 1;
    let body_to = part.end.saturating_sub(1);
    if body_from >= body_to {
        return vec![];
    }

    let field = format!(
        r"M2C_FIELD\(\s*{IDENT}\s*,\s*(?:s16|short)\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)"
    );
    let byte_cast = r"(?:\(\s*(?:s8|u8|char|signed\s+char|unsigned\s+char)\s*\*\s*\)\s*)";
    let raw_field = format!(
        r"\*\s*\(\s*(?:s16|short)\s*\*\s*\)\s*\(\s*{byte_cast}?{IDENT}\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)"
    );

    // Collect declared byte/void pointer types for parameters and locals so raw-deref
    // rewrites cast back to the pointer's declared type (e.g. `s8 *`) for C++ strictness.
    let hdr_start = part.opening.saturating_sub(256);
    let mut ptr_types: HashMap<String, String> = HashMap::new();
    let ptr_decl_re = re(&format!(
        r"\b(s8|u8|char|signed\s+char|unsigned\s+char|void)\s*\*\s*({IDENT})\b"
    ));
    for m in finditer(&ptr_decl_re, clean, hdr_start, body_to) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        let var = text(clean, m[4].unwrap(), m[5].unwrap());
        ptr_types.entry(var).or_insert_with(|| format!("{ty} *"));
    }

    // Form 1: M2C_FIELD(vt, s16 *, OFF) + [(s8 *)]base
    let rx_fwd = re(&format!(
        r"([\(,]\s*)({field})\s*\+\s*{byte_cast}?({IDENT})(\s*[\),])"
    ));
    // Form 2: (s8 *)base + M2C_FIELD(vt, s16 *, OFF)
    let rx_rev = re(&format!(
        r"([\(,]\s*){byte_cast}({IDENT})\s*\+\s*({field})(\s*[\),])"
    ));
    // Form 3 (raw): *(s16 *)(vt + OFF) + [(s8 *)]base
    let rx_raw_fwd = re(&format!(
        r"([\(,]\s*)({raw_field})\s*\+\s*({byte_cast})?({IDENT})(\s*[\),])"
    ));
    // Form 4 (raw): [(s8 *)]base + *(s16 *)(vt + OFF)
    let rx_raw_rev = re(&format!(
        r"([\(,]\s*)({byte_cast})?({IDENT})\s*\+\s*({raw_field})(\s*[\),])"
    ));

    let mut found: Vec<Edit> = Vec::new();
    for m in finditer(&rx_fwd, clean, body_from, body_to) {
        let f_start = m[4].unwrap();
        let f_end = m[5].unwrap();
        let b_start = m[6].unwrap();
        let b_end = m[7].unwrap();
        let field_s = text(clean, f_start, f_end);
        let base_s = text(clean, b_start, b_end);
        let repl = format!("(void *)((s32){field_s} + (s32){base_s})");
        found.push((f_start, b_end, cs(&repl)));
    }
    for m in finditer(&rx_rev, clean, body_from, body_to) {
        let prefix_end = m[3].unwrap();
        let b_start = m[4].unwrap();
        let b_end = m[5].unwrap();
        let f_start = m[6].unwrap();
        let f_end = m[7].unwrap();
        let base_s = text(clean, b_start, b_end);
        let field_s = text(clean, f_start, f_end);
        let repl = format!("(void *)((s32){field_s} + (s32){base_s})");
        found.push((prefix_end, f_end, cs(&repl)));
    }
    for m in finditer(&rx_raw_fwd, clean, body_from, body_to) {
        let f_start = m[4].unwrap();
        let f_end = m[5].unwrap();
        let has_cast = m[6].is_some();
        let b_start = m[8].unwrap();
        let b_end = m[9].unwrap();
        let base_s = text(clean, b_start, b_end);
        if !has_cast && !ptr_types.contains_key(&base_s) {
            continue;
        }
        let field_s = text(clean, f_start, f_end);
        let cast_ty = ptr_types
            .get(&base_s)
            .map(String::as_str)
            .unwrap_or("void *");
        let repl = format!("({cast_ty})((s32){field_s} + (s32){base_s})");
        found.push((f_start, b_end, cs(&repl)));
    }
    for m in finditer(&rx_raw_rev, clean, body_from, body_to) {
        let prefix_end = m[3].unwrap();
        let has_cast = m[4].is_some();
        let b_start = m[6].unwrap();
        let b_end = m[7].unwrap();
        let f_start = m[8].unwrap();
        let f_end = m[9].unwrap();
        let base_s = text(clean, b_start, b_end);
        if !has_cast && !ptr_types.contains_key(&base_s) {
            continue;
        }
        let field_s = text(clean, f_start, f_end);
        let cast_ty = ptr_types
            .get(&base_s)
            .map(String::as_str)
            .unwrap_or("void *");
        let repl = format!("({cast_ty})((s32){field_s} + (s32){base_s})");
        found.push((prefix_end, f_end, cs(&repl)));
    }

    found.sort_by_key(|e| e.0);
    found.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    found.truncate(LIMIT);

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for one in &found {
        let cand = edit(source, std::slice::from_ref(one));
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY), cand));
        }
    }
    if found.len() > 1 {
        let cand = edit(source, &found);
        if cand != source && !out.iter().any(|(_, c)| *c == cand) {
            out.push((cs(FAMILY_ALL), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "vtable_this_adjust_int_add.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, func: &str) -> Vec<(String, String)> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(f, t)| (f.into_iter().collect(), t.into_iter().collect()))
            .collect()
    }

    #[test]
    fn rewrites_vtable_this_adjust_with_byte_cast() {
        let src = "\
void func_80288040(void *arg0) {
    f32 sp58[16];
    void *temp_v0;

    temp_v0 = M2C_FIELD(arg0, void **, 0x1A0);
    M2C_FIELD(temp_v0, M2C_UNK (**)(void *, f32 *), 0x64)(M2C_FIELD(temp_v0, s16 *, 0x60) + (s8 *)arg0, sp58);
}
";
        let got = run(src, "func_80288040");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].0, FAMILY);
        assert!(got[0].1.contains(
            "M2C_FIELD(temp_v0, M2C_UNK (**)(void *, f32 *), 0x64)((void *)((s32)M2C_FIELD(temp_v0, s16 *, 0x60) + (s32)arg0), sp58);"
        ));
    }

    #[test]
    fn rewrites_reverse_order_and_uncast_base() {
        let src = "\
void f(u8 *arg0) {
    void *t = M2C_FIELD(arg0, void **, 0x10);
    M2C_FIELD(t, void (**)(void *), 0x24)((s8 *)arg0 + M2C_FIELD(t, s16 *, 0x20));
    M2C_FIELD(t, void (**)(void *, s32), 0x2C)(M2C_FIELD(t, s16 *, 0x28) + arg0, 1);
}
";
        let got = run(src, "f");
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(got[1].0, FAMILY);
        assert_eq!(got[2].0, FAMILY_ALL);
        assert!(got[2].1.contains(
            "M2C_FIELD(t, void (**)(void *), 0x24)((void *)((s32)M2C_FIELD(t, s16 *, 0x20) + (s32)arg0));"
        ));
        assert!(got[2].1.contains(
            "M2C_FIELD(t, void (**)(void *, s32), 0x2C)((void *)((s32)M2C_FIELD(t, s16 *, 0x28) + (s32)arg0), 1);"
        ));
    }

    #[test]
    fn skips_already_integer_cast_form() {
        let src = "\
void f(void *arg0) {
    void *t = M2C_FIELD(arg0, void **, 0x10);
    M2C_FIELD(t, void (**)(void *), 0x24)((void *)((s32)M2C_FIELD(t, s16 *, 0x20) + (s32)arg0));
}
";
        assert!(run(src, "f").is_empty());
    }

    #[test]
    fn rewrites_raw_deref_vtable_this_adjust_preserving_ptr_type() {
        let src = "\
void func_8028B7F0(s8 *arg0) {
    s8 *temp_v1;
    s8 * temp_v1_own;
    s8 *temp_v0;

    temp_v1_own = *(s8 **)(arg0 + 0xC);
    temp_v0 = *(s8 **)(temp_v1_own + 0xD8);
    *(f32 *)(arg0 + 0xAC) = (*(f32 (**)(s8 *))(temp_v0 + 0x3C))(*(s16 *)(temp_v0 + 0x38) + temp_v1_own);
    temp_v1 = *(s8 **)(arg0 + 0xC);
    temp_v0 = *(s8 **)(temp_v1 + 0xD8);
    *(f32 *)(arg0 + 0xB4) = (*(f32 (**)(s8 *))(temp_v0 + 0x4C))(temp_v1 + *(s16 *)(temp_v0 + 0x48));
}
";
        let got = run(src, "func_8028B7F0");
        assert_eq!(got.len(), 3);
        assert_eq!(got[0].0, FAMILY);
        assert_eq!(got[1].0, FAMILY);
        assert_eq!(got[2].0, FAMILY_ALL);
        assert!(got[2].1.contains(
            "(*(f32 (**)(s8 *))(temp_v0 + 0x3C))((s8 *)((s32)*(s16 *)(temp_v0 + 0x38) + (s32)temp_v1_own));"
        ));
        assert!(got[2].1.contains(
            "(*(f32 (**)(s8 *))(temp_v0 + 0x4C))((s8 *)((s32)*(s16 *)(temp_v0 + 0x48) + (s32)temp_v1));"
        ));
    }

    #[test]
    fn skips_raw_deref_with_non_pointer_base() {
        let src = "\
s32 f(s8 *vt, s32 x) {
    return (*(s32 (**)(s32))(vt + 0x10))(*(s16 *)(vt + 0x8) + x);
}
";
        assert!(run(src, "f").is_empty());
    }
}
