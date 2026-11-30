//! Collapse a float temporary stored to two consecutive `M2C_FIELD(..., f32 *, ...)`
//! destinations into a chained assignment (`field2 = field1 = expr;`) so GCC keeps
//! the result in `$f0` instead of allocating `$f2`.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "chained_float_field_store",
    families: &["chained_float_field_store"],
    needs: &["source", "name"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let rx = re_m(
        r"^([ \t]*)(temp_fv[0-9_]+)\s*=\s*([^;\n]+);\s*\n[ \t]*(M2C_FIELD\([^;\n]+,\s*f32\s*\*\s*,[^;\n]+\))\s*=\s*([A-Za-z_][A-Za-z0-9_]*);\s*\n[ \t]*(M2C_FIELD\([^;\n]+,\s*f32\s*\*\s*,[^;\n]+\))\s*=\s*([A-Za-z_][A-Za-z0-9_]*);",
    );
    let matches = finditer(&rx, source, 0, source.len());
    if matches.is_empty() {
        return vec![];
    }

    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    for m in &matches {
        let tmp = group(source, m, 2);
        if group(source, m, 5) != tmp || group(source, m, 7) != tmp {
            continue;
        }
        let indent: String = group(source, m, 1).iter().collect();
        let rhs: String = group(source, m, 3).iter().collect();
        let lhs1: String = group(source, m, 4).iter().collect();
        let lhs2: String = group(source, m, 6).iter().collect();
        let repl = cs(&format!("{indent}{lhs2} = {lhs1} = {rhs};"));
        edits.push((m[0].unwrap(), m[1].unwrap(), repl));
    }

    if edits.is_empty() {
        return vec![];
    }

    let mut patched: Vec<char> = Vec::with_capacity(source.len());
    let mut cursor = 0;
    for (s, e, repl) in edits {
        patched.extend_from_slice(&source[cursor..s]);
        patched.extend_from_slice(&repl);
        cursor = e;
    }
    patched.extend_from_slice(&source[cursor..]);
    if patched != source {
        vec![(cs("chained_float_field_store"), patched)]
    } else {
        vec![]
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "chained_float_field_store.variants" => {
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
    fn collapses_temp_fv0_double_store_into_chain() {
        let src = cs(
            "void f(void *p) {\n    f32 temp_fv0;\n    temp_fv0 = (f32) g(1, 2) / 100.0f;\n    M2C_FIELD(p, f32 *, 0xE4) = temp_fv0;\n    M2C_FIELD(p, f32 *, 0xE0) = temp_fv0;\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 1);
        let txt: String = res[0].1.iter().collect();
        assert!(txt.contains(
            "M2C_FIELD(p, f32 *, 0xE0) = M2C_FIELD(p, f32 *, 0xE4) = (f32) g(1, 2) / 100.0f;"
        ));
    }
}
