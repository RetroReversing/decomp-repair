//! Capture `unset_v0` return value from a `void`-declared callee.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_unset_v0_capture",
    families: &["void_call_unset_v0_capture"],
    needs: &["source", "name"],
    order: 155,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("unset_v0") {
        return vec![];
    }

    let rx = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\(([^;\n]*)\);[ \t]*\n[ \t]*([A-Za-z_][A-Za-z0-9_]*)[ \t]*=[ \t]*unset_v0;",
    );
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let indent: String = group(source, &m, 1).iter().collect();
        let callee: String = group(source, &m, 2).iter().collect();
        let args: String = group(source, &m, 3).iter().collect();
        let lhs: String = group(source, &m, 4).iter().collect();

        let void_decl = format!("void {callee}(");
        if !src.contains(&void_decl) {
            continue;
        }

        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();

        for ret_ty in ["s32 *", "s32 "] {
            let mut next = format!("{prefix}{indent}{lhs} = {callee}({args});{suffix}");
            next = next.replacen(&void_decl, &format!("{ret_ty}{callee}("), 1);
            if next != src {
                out.push((cs("void_call_unset_v0_capture"), cs(&next)));
            }
        }
        break;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_unset_v0_capture.variants" => {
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
    fn rewrites_void_call_unset_v0() {
        let src = cs("void func_80026690();\ns32 f(void) {\n    s32 unset_v0;\n    s32 *var_s0;\n    func_80026690(x);\n    var_s0 = unset_v0;\n    return 0;\n}\n");
        let res = variants(&src, &cs("f"));
        assert!(res.iter().any(|(_, t)| {
            let txt: String = t.iter().collect();
            txt.contains("s32 *func_80026690()") && txt.contains("var_s0 = func_80026690(x);")
        }));
    }
}
