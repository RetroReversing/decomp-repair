//! Rust-only repair: rewrite a C++ cfront/edgcpfe vtable `this`-adjustment pointer add
//! (`M2C_FIELD(vt, s16 *, OFF) + (s8 *)arg0` or `(s8 *)arg0 + M2C_FIELD(vt, s16 *, OFF)`) as an
//! explicit integer sum cast back to `void *` (`(void *)((s32)M2C_FIELD(vt, s16 *, OFF) + (s32)arg0)`).
//!
//! ```text
//! M2C_FIELD(v, F, 0x64)(M2C_FIELD(v, s16 *, 0x60) + (s8 *)arg0, sp58);
//!   ->
//! M2C_FIELD(v, F, 0x64)((void *)((s32)M2C_FIELD(v, s16 *, 0x60) + (s32)arg0), sp58);
//! ```
//!
//! Why (N64 `ido-7.1-ncc -O2 -mips2 -G 0 -non_shared -Wab,-r4300_mul`, `func_80288040` in Aero
//! Fighters Assault, score 20 -> 0 with commutative float swaps under `ido-7.1-ncc`, 10 -> 0 from
//! the `ido-7.1` saved best):
//! Under IDO 7.1's C++ frontend (`edgcpfe` / `ido-7.1-ncc`), pointer addition `off + (s8 *)ptr` is
//! normalised with the pointer operand first (`addu $a0, $s0, $t6`), whereas the target virtual
//! call thunk emits `addu $a0, $t6, $s0` with the `s16` offset first. Performing the sum on `(s32)`
//! operands preserves the written operand order (`offset + this`) and casts back to `void *`.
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

    // Form 1: M2C_FIELD(vt, s16 *, OFF) + [(s8 *)]base
    let rx_fwd = re(&format!(
        r"([\(,]\s*)({field})\s*\+\s*{byte_cast}?({IDENT})(\s*[\),])"
    ));
    // Form 2: (s8 *)base + M2C_FIELD(vt, s16 *, OFF)
    let rx_rev = re(&format!(
        r"([\(,]\s*){byte_cast}({IDENT})\s*\+\s*({field})(\s*[\),])"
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
}
