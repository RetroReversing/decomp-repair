//! Widen a `u8 *` / `s8 *` store of a >8-bit hex constant (e.g. `0x205080`,
//! `0x804080C0`) to `s32 *` when written via `(*(u8 *)((s8 *)p + off)) = 0x...;`
//! or `M2C_FIELD(p, u8 *, off) = 0x...;`.
//!
//! When GCC emits `sw` of a 32-bit RGB/ARGB constant followed by `sb` of the
//! alpha byte at the same offset (seen in `func_8001591C`, `func_800098D8`,
//! `func_80015A80`), m2c narrows the 32-bit store to `u8 *`, truncating the
//! color constant. Widening the wide-constant store back to `s32 *` restores
//! the `sw` instruction.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "same_offset_u8_wide_const_store",
    families: &["same_offset_u8_wide_const_store"],
    needs: &["source", "name"],
    order: 172,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"\(\*\(\s*(u8|s8)\s*\*\)\(\(s8\s*\*\)[A-Za-z_][A-Za-z0-9_]*\s*\+\s*(?:0x[0-9A-Fa-f]+|\d+)\)\)\s*=\s*(0x[0-9A-Fa-f]{3,8})\s*;",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut targets: Vec<(usize, usize)> = Vec::new();
    for m in &matches {
        let hex_str: String = group(source, m, 2).iter().collect();
        if let Ok(val) = u32::from_str_radix(hex_str.trim_start_matches("0x").trim_start_matches("0X"), 16) {
            if val > 0xFF {
                targets.push((m[2].unwrap(), m[3].unwrap()));
            }
        }
    }

    if targets.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for ty in ["s32", "u32"] {
        let ty_chars = cs(ty);
        let mut patched: Vec<char> = Vec::with_capacity(source.len() + targets.len() * 2);
        let mut cursor = 0;
        for &(s, e) in &targets {
            patched.extend_from_slice(&source[cursor..s]);
            patched.extend_from_slice(&ty_chars);
            cursor = e;
        }
        patched.extend_from_slice(&source[cursor..]);
        if patched != source {
            out.push((cs("same_offset_u8_wide_const_store"), patched));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_offset_u8_wide_const_store.variants" => {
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
    fn widens_expanded_u8_wide_const_store_to_s32() {
        let src = cs(
            "void f(void *p) {\n    (*(u8 *)((s8 *)p + 0x150)) = 0x205080;\n    (*(u8 *)((s8 *)p + 0x150)) = 0xFF;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("(*(s32 *)((s8 *)p + 0x150)) = 0x205080;"));
        assert!(txt.contains("(*(u8 *)((s8 *)p + 0x150)) = 0xFF;"));
    }
}
