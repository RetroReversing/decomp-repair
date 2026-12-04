//! Capture the return value of a `void`-declared allocator/helper call into
//! `unset_v0` when `unset_v0` is tested in a following `if (unset_v0 != 0)`
//! or `if (unset_v0 != NULL)` guard.

use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_alloc_return_unset_v0",
    families: &["void_alloc_return_unset_v0"],
    needs: &["source", "name"],
    order: 169,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let call_rx = re_m(
        r"^([ \t]*)(func_[0-9A-Fa-f]{8})\(([^;\n]*)\);[ \t]*\n([ \t]*if\s*\(\s*unset_v0\s*(?:!=|==)\s*(?:0|NULL)\s*\))",
    );
    let matches = finditer(&call_rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let m = &matches[0];
    let indent: String = group(source, m, 1).iter().collect();
    let callee: String = group(source, m, 2).iter().collect();
    let args: String = group(source, m, 3).iter().collect();
    let if_line: String = group(source, m, 4).iter().collect();
    let (m_start, m_end) = (m[0].unwrap(), m[1].unwrap());

    let decl_rx = re(&format!(r"\bvoid\s+{}\s*\(", callee));
    let decl_matches = finditer(&decl_rx, source, 0, source.len());
    if decl_matches.is_empty() {
        return vec![];
    }
    let d_start = decl_matches[0][0].unwrap();
    let d_end = d_start + 4;
    if d_start >= m_start {
        return vec![];
    }

    let repl = cs(&format!("{indent}unset_v0 = {callee}({args});\n{if_line}"));
    let mut out = Vec::new();
    for ret_ty in ["s32", "void *"] {
        let mut patched: Vec<char> = Vec::with_capacity(source.len() + 32);
        patched.extend_from_slice(&source[..d_start]);
        patched.extend_from_slice(&cs(ret_ty));
        patched.extend_from_slice(&source[d_end..m_start]);
        patched.extend_from_slice(&repl);
        patched.extend_from_slice(&source[m_end..]);
        if patched != source {
            out.push((cs("void_alloc_return_unset_v0"), patched));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_alloc_return_unset_v0.variants" => {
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
    fn captures_void_alloc_into_unset_v0_before_if() {
        let src = cs(
            "void func_80026690(s32);\ns32 f(s16 arg0) {\n    s32 unset_v0;\n    func_80026690(0x10);\n    if (unset_v0 != 0) {\n        return unset_v0;\n    }\n    return 0;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 2);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("s32 func_80026690(s32);"));
        assert!(txt.contains("unset_v0 = func_80026690(0x10);"));
    }
}
