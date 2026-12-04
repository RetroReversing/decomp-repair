//! Fix `(s32)held_D_XXXXXXXX` missing dereference -> `*held_D_XXXXXXXX` and reuse
//! `*held_D_XXXXXXXX = ...` for subsequent stores to `D_XXXXXXXX`.

use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "held_global_ptr_missing_deref",
    families: &["held_global_ptr_missing_deref"],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("held_D_") {
        return vec![];
    }

    let rx = re(r"\(s32\)\s*(held_(D_[0-9A-Fa-f]{8}))");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let held_var: String = group(source, &m, 1).iter().collect();
        let sym: String = group(source, &m, 2).iter().collect();
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let mut next = format!("{prefix}*{held_var}{suffix}");
        next = next.replace(&format!("{sym} = "), &format!("*{held_var} = "));
        if next != src {
            out.push((cs("held_global_ptr_missing_deref"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "held_global_ptr_missing_deref.variants" => {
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
    fn derefs_held_global_ptr() {
        let src = cs("void f(void) { s32 *held_D_8011F7DC = &D_8011F7DC; s32 a = (s32)held_D_8011F7DC; D_8011F7DC = a | 0x20; }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("s32 a = *held_D_8011F7DC;"));
        assert!(txt.contains("*held_D_8011F7DC = a | 0x20;"));
    }
}
