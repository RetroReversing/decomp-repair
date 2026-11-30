//! Rewrite `local = alloc_call(...); M2C_FIELD(p, T *, off) = local;` into
//! `M2C_FIELD(p, T *, off) = alloc_call(...); local = M2C_FIELD(p, T *, off);`
//! so GCC stores `$v0` directly before moving it to another register.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "alloc_store_then_reload_local",
    families: &["alloc_store_then_reload_local"],
    needs: &["source", "name"],
    order: 171,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\s*=\s*(func_[0-9A-Fa-f]{8}\([^;\n]*\));\s*\n[ \t]*(M2C_FIELD\([^;\n]+\))\s*=\s*([A-Za-z_][A-Za-z0-9_]*);",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    for m in matches.iter().take(4) {
        let local = group(source, m, 2);
        if group(source, m, 5) != local {
            continue;
        }
        let indent: String = group(source, m, 1).iter().collect();
        let local_s: String = local.iter().collect();
        let call_s: String = group(source, m, 3).iter().collect();
        let field_s: String = group(source, m, 4).iter().collect();
        let repl = cs(&format!(
            "{indent}{field_s} = {call_s};\n{indent}{local_s} = {field_s};"
        ));
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let mut patched: Vec<char> = Vec::with_capacity(source.len() + 32);
        patched.extend_from_slice(&source[..s]);
        patched.extend_from_slice(&repl);
        patched.extend_from_slice(&source[e..]);
        if patched != source {
            out.push((cs("alloc_store_then_reload_local"), patched));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "alloc_store_then_reload_local.variants" => {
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
    fn rewrites_alloc_store_then_reload() {
        let src = cs(
            "void f(void *p) {\n    void *extra;\n    extra = func_80026690(0x10);\n    M2C_FIELD(p, void **, 0x94) = extra;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("M2C_FIELD(p, void **, 0x94) = func_80026690(0x10);"));
        assert!(txt.contains("extra = M2C_FIELD(p, void **, 0x94);"));
    }
}
