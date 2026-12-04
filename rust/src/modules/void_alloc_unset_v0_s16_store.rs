//! Capture `void *` from a `void`-declared allocator call and narrow `*(s32 *)unset_v0 = K;`
//! to `*(s16 *)p = K;` when followed by `M2C_FIELD(unset_v0, s16 *, 2)`.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_alloc_unset_v0_s16_store",
    families: &["void_alloc_unset_v0_s16_store"],
    needs: &["source", "name"],
    order: 167,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("unset_v0") || !src.contains("*(s32 *)unset_v0 =") {
        return vec![];
    }

    let rx = re_m(r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\(([^;\n]+)\);[ \t]*\n([ \t]*)M2C_FIELD\(([^,]+),\s*s32\s*\*\s*,\s*([^)]+)\)\s*=\s*\(s32\)\s*unset_v0;");
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let ind1: String = group(source, &m, 1).iter().collect();
        let callee: String = group(source, &m, 2).iter().collect();
        let args: String = group(source, &m, 3).iter().collect();
        let ind2: String = group(source, &m, 4).iter().collect();
        let base: String = group(source, &m, 5).iter().collect();
        let off: String = group(source, &m, 6).iter().collect();

        let void_decl = format!("void {callee}(");
        if !src.contains(&void_decl) {
            continue;
        }
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let mut next = format!(
            "{prefix}{ind1}unset_v0 = {callee}({args});\n{ind2}M2C_FIELD({base}, void **, {off}) = unset_v0;{suffix}"
        );
        next = next.replacen(&void_decl, &format!("void *{callee}("), 1);
        next = next.replacen("s32 unset_v0;", "void *unset_v0;", 1);
        next = next.replace("*(s32 *)unset_v0 =", "*(s16 *)unset_v0 =");
        if next != src {
            out.push((cs("void_alloc_unset_v0_s16_store"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_alloc_unset_v0_s16_store.variants" => {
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
    fn captures_alloc_and_narrows_s16_store() {
        let src = cs("void func_80026690(s32);\nvoid f(void *v) {\n    s32 unset_v0;\n    func_80026690(0xC);\n    M2C_FIELD(v, s32 *, 0x94) = (s32) unset_v0;\n    *(s32 *)unset_v0 = 1;\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("void *func_80026690(s32);"));
        assert!(txt.contains("*(s16 *)unset_v0 = 1;"));
    }
}
