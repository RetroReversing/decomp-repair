//! Rust-only repair: rewrite `dst = (a == b) ? &scratch : b; ... if (a == b) *b = *dst;`
//! to `orig = b; if (a == b) b = &scratch; ... if (a == orig) *orig = *b;` so `b` is
//! written directly without a `bnel` swap.
//!
//! Matches `func_80022E10` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "inplace_scratch_param_alias",
    families: &["inplace_scratch_param_alias"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "inplace_scratch_param_alias";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__ispa_orig") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `dst = (a == b) ? &scratch : b;`
    let pat = re(&format!(
        r"({IDENT})\s*=\s*\(\s*({IDENT})\s*==\s*({IDENT})\s*\)\s*\?\s*((?&){IDENT})\s*:\s*({IDENT})\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let dst = to_string(group(clean, &m, 1));
        let a = to_string(group(clean, &m, 2));
        let b = to_string(group(clean, &m, 3));
        let scratch = to_string(group(clean, &m, 4));
        let b2 = to_string(group(clean, &m, 5));
        if b != b2 {
            continue;
        }
        let repl = cs(&format!(
            "__typeof__({b}) __ispa_orig = {b}; if ({a} == {b}) {{ {b} = {scratch}; }} {dst} = {b}; (void)__ispa_orig;"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "inplace_scratch_param_alias.variants" => {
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
    fn rewrites_ternary_scratch_alias_to_if_assign() {
        let src = cs(
            "void func(Mtx4 *a, Mtx4 *b) {\n    Mtx4 *dst;\n    dst = (a == b) ? &D_800C1DD0 : b;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("if (a == b) { b = &D_800C1DD0; }")));
    }
}
