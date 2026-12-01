//! Retype local `M2C_UNK` / `s32` arrays to `f32` when elements are assigned
//! `f32` literals (e.g. `sp10[4] = 1.0f;`).
//!
//! When m2c emits `M2C_UNK sp10[8];` and initializes an identity quaternion or
//! float buffer with `sp10[4] = 1.0f;` (seen in `func_8001F86C`), GCC converts
//! `1.0f` to integer `1` (`addiu $v0, $zero, 1`) instead of storing the
//! IEEE-754 float bits (`lui $at, 0x3f80; mtc1 $at, $f0`). Retyping the array
//! to `f32` restores the exact float store.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "unk_array_f32_literal_to_f32",
    families: &["unk_array_f32_literal_to_f32"],
    needs: &["source", "name"],
    order: 176,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let decl_rx = re(r"([ \t]*)(M2C_UNK|s32|u32)\s+([A-Za-z_][A-Za-z0-9_]*)\s*\[\s*(\d+)\s*\]\s*;");
    let decls = finditer(&decl_rx, source, 0, source.len());
    if decls.is_empty() {
        return vec![];
    }

    let mut replacements: Vec<(usize, usize, String)> = Vec::new();
    for m in &decls {
        let indent: String = group(source, m, 1).iter().collect();
        let arr_name: String = group(source, m, 3).iter().collect();
        let arr_len: String = group(source, m, 4).iter().collect();

        // Check if any element of `arr_name` is assigned a float literal like `1.0f` or `-0.5f`.
        let float_assign_pat = format!(
            r"\b{}\s*\[\s*\d+\s*\]\s*=\s*-?(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]\s*;",
            arr_name
        );
        let float_rx = re(&float_assign_pat);
        if finditer(&float_rx, source, 0, source.len()).is_empty() {
            continue;
        }

        // Guard: do not retype if any element is assigned a non-zero integer literal.
        let int_assign_pat = format!(
            r"\b{}\s*\[\s*\d+\s*\]\s*=\s*(?:0[xX][0-9A-Fa-f]+|-?[1-9]\d*)\s*;",
            arr_name
        );
        let int_rx = re(&int_assign_pat);
        if !finditer(&int_rx, source, 0, source.len()).is_empty() {
            continue;
        }

        let start = m[0].unwrap();
        let end = m[1].unwrap();
        replacements.push((start, end, format!("{}f32 {}[{}];", indent, arr_name, arr_len)));
    }

    if replacements.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for (start, end, rep) in replacements {
        patched.extend_from_slice(&source[cursor..start]);
        patched.extend_from_slice(&cs(&rep));
        cursor = end;
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched == source {
        return vec![];
    }
    vec![(cs("unk_array_f32_literal_to_f32"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "unk_array_f32_literal_to_f32.variants" => {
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
    fn retypes_unk_array_with_f32_literal_assignment() {
        let src = cs(
            "void f(void) {\n    M2C_UNK sp10[8];\n    sp10[1] = 0;\n    sp10[4] = 1.0f;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("f32 sp10[8];"));
    }

    #[test]
    fn skips_array_with_nonzero_int_assignment() {
        let src = cs(
            "void f(void) {\n    M2C_UNK sp10[8];\n    sp10[1] = 5;\n    sp10[4] = 1.0f;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
