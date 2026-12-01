//! Cast `&sym` to `(s8 *)&sym` in `(&sym + offset)` when `sym` is declared as
//! `extern M2C_UNK sym;` or `extern s32 sym;` (4-byte stride instead of byte
//! stride).
//!
//! When m2c emits `(&func_80120F8C + 0xC8)` with `extern M2C_UNK func_80120F8C;`
//! (seen in `func_8011AB6C`), C pointer arithmetic scales `0xC8` by `sizeof(M2C_UNK)`
//! (4), producing `+0x320` instead of `+0xC8`. Casting `&sym` to `(s8 *)&sym`
//! restores the exact byte offset.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "extern_unk_addr_plus_offset_to_s8",
    families: &["extern_unk_addr_plus_offset_to_s8"],
    needs: &["source", "name"],
    order: 177,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let decl_rx = re(r"extern\s+(?:M2C_UNK|s32|u32)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;");
    let decls = finditer(&decl_rx, source, 0, source.len());
    if decls.is_empty() {
        return vec![];
    }

    let mut syms: Vec<String> = Vec::new();
    for m in &decls {
        let sym: String = group(source, m, 1).iter().collect();
        if !syms.contains(&sym) {
            syms.push(sym);
        }
    }

    let expr_rx = re(r"\(\s*&([A-Za-z_][A-Za-z0-9_]*)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)");
    let matches = finditer(&expr_rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len() + 32);
    let mut cursor = 0;
    let mut changed = false;
    for m in &matches {
        let sym: String = group(source, m, 1).iter().collect();
        if !syms.contains(&sym) {
            continue;
        }
        let off: String = group(source, m, 2).iter().collect();
        let start = m[0].unwrap();
        let end = m[1].unwrap();
        patched.extend_from_slice(&source[cursor..start]);
        patched.extend_from_slice(&cs(&format!("((s8 *)&{} + {})", sym, off)));
        cursor = end;
        changed = true;
    }
    if !changed {
        return vec![];
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched == source {
        return vec![];
    }
    vec![(cs("extern_unk_addr_plus_offset_to_s8"), patched)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "extern_unk_addr_plus_offset_to_s8.variants" => {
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
    fn rewrites_extern_unk_addr_plus_offset() {
        let src = cs(
            "extern M2C_UNK func_80120F8C;\nvoid f(void) { g((s32) (&func_80120F8C + 0xC8)); }\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("((s8 *)&func_80120F8C + 0xC8)"));
    }

    #[test]
    fn skips_non_extern_unk_symbol() {
        let src = cs("extern u8 D_80120F8C;\nvoid f(void) { g((s32) (&D_80120F8C + 0xC8)); }\n");
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
