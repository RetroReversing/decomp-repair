//! Widen `M2C_FIELD(ptr, u8 *, off) = 0xXXXXXX;` when a >8-bit constant is stored into a byte field.
//!
//! m2c sometimes types a 32-bit RGBA/packed color store as `u8 *` with a 24-bit
//! constant (e.g. `0x808080`), which GCC truncates to `sb 0x80`. Widening to `s32 *`
//! (and testing `0x80808080` when `0x808080`) restores the `sw`.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "wide_const_to_u8_field_store",
    families: &["wide_const_to_u8_field_store"],
    needs: &["source", "name"],
    order: 161,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("M2C_FIELD(") {
        return vec![];
    }

    let rx = re(r"M2C_FIELD\(([^,]+),\s*(?:u8|s8)\s*\*\s*,\s*([^)]+)\)\s*=\s*(0x[0-9A-Fa-f]{3,8});");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let ptr: String = group(source, &m, 1).iter().collect();
        let off: String = group(source, &m, 2).iter().collect();
        let val: String = group(source, &m, 3).iter().collect();
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();

        let next1 = format!("{prefix}M2C_FIELD({ptr}, s32 *, {off}) = {val};{suffix}");
        if next1 != src {
            out.push((cs("wide_const_to_u8_field_store"), cs(&next1)));
        }
        if val.len() == 8 {
            // e.g. 0x808080 -> 0x80808080
            let byte = &val[2..4];
            if &val[4..6] == byte && &val[6..8] == byte {
                let next2 = format!("{prefix}M2C_FIELD({ptr}, s32 *, {off}) = {val}{byte};{suffix}");
                if next2 != src {
                    out.push((cs("wide_const_to_u8_field_store"), cs(&next2)));
                }
            }
        }
        break;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wide_const_to_u8_field_store.variants" => {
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
    fn widens_u8_field_store_with_wide_hex_const() {
        let src = cs("void f(void *s0) { M2C_FIELD(s0, u8 *, 0x10C) = 0x808080; }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let t1: String = res[1].1.iter().collect();
        assert!(t1.contains("M2C_FIELD(s0, s32 *, 0x10C) = 0x80808080;"));
    }
}
