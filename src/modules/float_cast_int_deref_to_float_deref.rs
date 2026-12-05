//! Rewrite spurious `(f32)*(s32 *)` field dereferences to `*(f32 *)` / `*(volatile f32 *)`.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_cast_int_deref_to_float_deref",
    families: &["float_cast_int_deref_to_float_deref"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("(f32)") {
        return vec![];
    }

    let rx = re(r"\(\(f32\)\s*\*\((?:s32|u32)\s*\*\)\s*(\([^;{}]+\))\)");
    let mut out = Vec::new();
    if let Some(m) = finditer(&rx, source, 0, source.len()).first() {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let addr_expr: String = group(source, m, 1).iter().collect();
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        for ptr_ty in ["f32 *", "volatile f32 *"] {
            let next = format!("{prefix}(*({ptr_ty}){addr_expr}){suffix}");
            if next != src {
                out.push((cs("float_cast_int_deref_to_float_deref"), cs(&next)));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_cast_int_deref_to_float_deref.variants" => {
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
    fn rewrites_float_cast_of_s32_deref() {
        let src = cs("void f(void *arg0) { if (((f32)*(s32 *)((s8 *)arg0 + 0xF8)) < 1.0f) {} }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let t0: String = res[0].1.iter().collect();
        let t1: String = res[1].1.iter().collect();
        assert!(t0.contains("(*(f32 *)((s8 *)arg0 + 0xF8))"));
        assert!(t1.contains("(*(volatile f32 *)((s8 *)arg0 + 0xF8))"));
    }
}
