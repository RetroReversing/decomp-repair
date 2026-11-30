//! Hoist an indexed indirect function-pointer call into a local before calling it:
//! `return (*(Fn **)...)[idx](args);` -> `Fn fn = (*(Fn **)...)[idx]; return fn(args);`.
//!
//! Under GCC 2.7.2 `-O2 -g`, binding the function pointer to a local lets the scheduler
//! fill the `jalr` delay slot with a stack argument store.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "hoist_indirect_callee_local",
    families: &["hoist_indirect_callee_local"],
    needs: &["source", "name"],
    order: 165,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("return (*(") {
        return vec![];
    }

    let rx = re_m(
        r"^([ \t]*)return[ \t]+(\(\*\(([A-Za-z_][A-Za-z0-9_]*)[ \t]*\*\*\)[^;\n]+\)\[[^\]]+\])\(([^;\n]*)\);",
    );
    let mut out = Vec::new();
    for m in finditer(&rx, source, 0, source.len()) {
        let ind: String = group(source, &m, 1).iter().collect();
        let callee_expr: String = group(source, &m, 2).iter().collect();
        let fn_ty: String = group(source, &m, 3).iter().collect();
        let args: String = group(source, &m, 4).iter().collect();
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let prefix: String = source[..start].iter().collect();
        let suffix: String = source[end..].iter().collect();
        let next = format!(
            "{prefix}{ind}{{\n{ind}    {fn_ty} __fn = {callee_expr};\n{ind}    return __fn({args});\n{ind}}}{suffix}"
        );
        if next != src {
            out.push((cs("hoist_indirect_callee_local"), cs(&next)));
            break;
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "hoist_indirect_callee_local.variants" => {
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
    fn hoists_indirect_callee_local() {
        let src = cs("s32 f(void *arg0, s32 idx) {\n    return (*(Fn1140 **)((u8 *)arg0 + 0x14))[idx](arg0);\n}\n");
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains("Fn1140 __fn = (*(Fn1140 **)((u8 *)arg0 + 0x14))[idx];"));
        assert!(txt.contains("return __fn(arg0);"));
    }
}
