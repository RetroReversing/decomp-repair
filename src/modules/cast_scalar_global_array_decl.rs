//! Rewrite cast-indexed scalar global declarations into typed array declarations.

use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cast_scalar_global_array_decl",
    families: &["cast_scalar_global_array_decl"],
    needs: &["source", "name"],
    order: 156,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    let rx = re(r"\(\(([A-Za-z0-9_]+)\s*\*\)(D_[0-9A-Fa-f]{8})\)\[([^\]]+)\]");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let elem_ty: String = group(source, &m, 1).iter().collect();
        let sym: String = group(source, &m, 2).iter().collect();
        let decl_rx = re_m(&format!(r"^extern\s+[A-Za-z0-9_]+\s+{sym};"));
        let decls = finditer(&decl_rx, source, 0, source.len());
        let Some(dm) = decls.first() else {
            continue;
        };
        let (ds, de) = (dm[0].unwrap(), dm[1].unwrap());
        let mut next: String = source[..ds].iter().collect();
        next.push_str(&format!("extern {elem_ty} {sym}[];"));
        next.push_str(&source[de..].iter().collect::<String>());
        let needle = format!("(({elem_ty} *){sym})[");
        let needle_nospace = format!("(({elem_ty}*){sym})[");
        let repl = format!("{sym}[");
        next = next.replace(&needle, &repl).replace(&needle_nospace, &repl);
        if next != src {
            out.push((cs("cast_scalar_global_array_decl"), cs(&next)));
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cast_scalar_global_array_decl.variants" => {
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
    fn rewrites_cast_scalar_global_to_array() {
        let src = cs("extern s32 D_80085658;\ns32 f(s32 i) { return ((s16 *)D_80085658)[i]; }\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("extern s16 D_80085658[];"));
        assert!(txt.contains("D_80085658[i]"));
    }
}
