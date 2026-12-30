//! Narrow a duplicate 32-bit `M2C_FIELD` store at the same `(base, offset)`
//! to `u8 *` / `s8 *` (e.g. `sw` of an ARGB word followed by `sb` of alpha).

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "same_offset_word_then_byte_store",
    families: &["same_offset_word_then_byte_store"],
    needs: &["source", "name", "asm"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// How many `sb` at `offset` of a register other than `$sp` the listing has.
fn byte_stores(asm: &str, offset: u64) -> usize {
    let zero = if offset == 0 { "|0" } else { "" };
    let store = re(&format!(r"\bsb\s+\$\w+,\s*(?:0x{offset:X}{zero})\(\$(?!sp\b)\w+\)"));
    store.find_all(&cs(asm)).len()
}

/// `variants(source, name, asm)`: only as many stores are narrowed as the target makes bytes at that offset.
pub fn variants(source: &[char], _name: &[char], asm: &str) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re(
        r"M2C_FIELD\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*,\s*(s32|u32)\s*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=\s*[^;]+;",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.len() < 2 {
        return vec![];
    }

    let mut targets: Vec<(usize, usize, Option<u64>)> = Vec::new();
    for i in 1..matches.len() {
        let base_i = group(source, &matches[i], 1);
        let off_i = group(source, &matches[i], 3);
        let start_i = matches[i][0].unwrap();
        let mut has_prev = false;
        for j in (0..i).rev() {
            let end_j = matches[j][1].unwrap();
            if start_i.saturating_sub(end_j) > 400 {
                break;
            }
            if group(source, &matches[j], 1) == base_i && group(source, &matches[j], 3) == off_i {
                has_prev = true;
                break;
            }
        }
        let off: String = off_i.iter().collect();
        let off = match off.strip_prefix("0x") {
            Some(hex) => u64::from_str_radix(hex, 16).ok(),
            None => off.parse().ok(),
        };
        let listed = off.map_or(0, |o| byte_stores(asm, o));
        let narrowed = targets.iter().filter(|t: &&(usize, usize, Option<u64>)| t.2 == off).count();
        if has_prev && narrowed < listed {
            targets.push((matches[i][4].unwrap(), matches[i][5].unwrap(), off));
        }
    }

    if targets.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for ty in ["u8", "s8"] {
        let ty_chars = cs(ty);
        let mut patched: Vec<char> = Vec::with_capacity(source.len());
        let mut cursor = 0;
        for &(s, e, _) in &targets {
            patched.extend_from_slice(&source[cursor..s]);
            patched.extend_from_slice(&ty_chars);
            cursor = e;
        }
        patched.extend_from_slice(&source[cursor..]);
        if patched != source {
            out.push((cs("same_offset_word_then_byte_store"), patched));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "same_offset_word_then_byte_store.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &a.get(2).map_or_else(String::new, |t| text(t).iter().collect()));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn narrows_second_same_offset_store_to_u8() {
        let src = cs(
            "void f(void *p, s32 arg4) {\n    M2C_FIELD(p, s32 *, 0x10C) = arg4;\n    M2C_FIELD(p, f32 *, 0xA4) = 1.0f;\n    M2C_FIELD(p, s32 *, 0x10C) = 0x80;\n}\n",
        );
        let res = variants(&src, &cs("f"), "/* 0 */  sb         $t0, 0x10C($a0)");
        assert!(variants(&src, &cs("f"), "/* 0 */  sw         $t0, 0x10C($a0)").is_empty());
        assert_eq!(res.len(), 2);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(p, s32 *, 0x10C) = arg4;"));
        assert!(txt.contains("M2C_FIELD(p, u8 *, 0x10C) = 0x80;"));
    }
}
