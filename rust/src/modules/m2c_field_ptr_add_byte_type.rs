//! Rewrite `M2C_FIELD(..., M2C_UNK **, off) + N` to `M2C_FIELD(..., s8 **, off) + N`.
//!
//! Because `M2C_UNK *` is `s32 *`, adding `N` scales by 4 (`addiu $r, $r, N*4`),
//! whereas byte pointer arithmetic (`s8 **`) adds `N` bytes directly.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "m2c_field_ptr_add_byte_type",
    families: &["m2c_field_ptr_add_byte_type"],
    needs: &["source", "name"],
    order: 159,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("M2C_UNK **") {
        return vec![];
    }

    let rx = re(r"M2C_FIELD\(([^;]+?),\s*M2C_UNK\s*\*\*\s*,\s*([^)]+)\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let base: String = group(source, &m, 1).iter().collect();
        let off: String = group(source, &m, 2).iter().collect();
        let addend: String = group(source, &m, 3).iter().collect();
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!("{prefix}M2C_FIELD({base}, s8 **, {off}) + {addend}{suffix}");
        if next != src {
            out.push((cs("m2c_field_ptr_add_byte_type"), cs(&next)));
            if out.len() >= 3 {
                break;
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_field_ptr_add_byte_type.variants" => {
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
    fn rewrites_m2c_unk_ptr_add_to_s8_ptr() {
        let src = cs("void f(void *p) { g(M2C_FIELD(p, M2C_UNK **, 4) + 0x14); }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(p, s8 **, 4) + 0x14"));
    }
}
