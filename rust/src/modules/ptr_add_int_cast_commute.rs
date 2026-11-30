//! Cast pointer addend to `(s32)` in `((idx * stride) + ptr)` to flip `addu` operand order.
//!
//! GCC 2.7.2 puts pointer operands first in `addu $v0, $s0, $v0`, whereas casting
//! the pointer to `(s32)` puts the scaled index first: `addu $v0, $v0, $s0`.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ptr_add_int_cast_commute",
    families: &["ptr_add_int_cast_commute"],
    needs: &["source", "name"],
    order: 163,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains(" * ") || !src.contains(" + ") {
        return vec![];
    }

    let rx = re(r"\(\(([^()]+?\s*\*\s*(?:0x[0-9A-Fa-f]+|\d+))\)\s*\+\s*([A-Za-z_][A-Za-z0-9_]*)\)");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let mul_expr: String = group(source, &m, 1).iter().collect();
        let ptr_var: String = group(source, &m, 2).iter().collect();
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!("{prefix}(({mul_expr}) + (s32){ptr_var}){suffix}");
        if next != src {
            out.push((cs("ptr_add_int_cast_commute"), cs(&next)));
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
        "ptr_add_int_cast_commute.variants" => {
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
    fn casts_ptr_addend_to_s32() {
        let src = cs("void f(void *var_s0, s32 n) { char *p = (char *)((n * 0x18) + var_s0); }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("((n * 0x18) + (s32)var_s0)"));
    }
}
