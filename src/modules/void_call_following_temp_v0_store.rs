//! Capture return value of a `void`-declared callee when followed by `dst = (T) temp_v0...;`.
//!
//! When m2c declares `void func_8002050C();` and emits:
//! ```c
//! func_8002050C(5);
//! M2C_FIELD(buf, s16 *, 0x18) = (s16) temp_v0_2;
//! ```
//! rewrite the prototype to `s32 func_8002050C(` and capture the call result directly:
//! `M2C_FIELD(buf, s16 *, 0x18) = func_8002050C(5);`.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_following_temp_v0_store",
    families: &["void_call_following_temp_v0_store"],
    needs: &["source", "name"],
    order: 162,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("temp_v0") {
        return vec![];
    }

    let rx = re_m(
        r"^([ \t]*)([A-Za-z_][A-Za-z0-9_]*)\(([^;\n]*)\);[ \t]*\n[ \t]*([^=\n;]+?)[ \t]*=[ \t]*(?:\([A-Za-z0-9_ *]+\)[ \t]*)?(temp_v0[A-Za-z0-9_]*);",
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
        let mut next = format!("{prefix}{indent}{lhs} = {callee}({args});{suffix}");
        next = next.replacen(&void_decl, &format!("s32 {callee}("), 1);
        if next != src {
            out.push((cs("void_call_following_temp_v0_store"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_following_temp_v0_store.variants" => {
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
    fn captures_void_callee_before_temp_v0_store() {
        let src = cs("void func_8002050C();\nvoid f(void) {\n    func_8002050C(5);\n    M2C_FIELD(buf, s16 *, 0x18) = (s16) temp_v0_2;\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("s32 func_8002050C();"));
        assert!(txt.contains("M2C_FIELD(buf, s16 *, 0x18) = func_8002050C(5);"));
    }
}
