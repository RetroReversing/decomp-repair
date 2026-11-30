//! Rust-only repair: collapse `t = x - 1; x = t; if ((t == 0) && cond)` into `if (--x == 0 && cond)`.
//!
//! Matches MIPS GCC's codegen for reference-count decrement guards (`if (--res->refcount == 0 && ...)`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "refcount_predec_and_guard",
    families: &["refcount_predec_and_guard"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "refcount_predec_and_guard";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let lval = format!(r"(?:M2C_FIELD\([^()\n]+\)|{IDENT}(?:(?:->|\.)\w+)*)");
    let pat = re(&format!(
        r"({IDENT})\s*=\s*({lval})\s*-\s*1\s*;\s*\2\s*=\s*\1\s*;\s*if\s*\(\s*\(?\s*\1\s*==\s*0\s*\)?\s*&&"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let lhs = to_string(group(clean, &m, 2));
        let repl = format!("if ((--{lhs} == 0) &&");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "refcount_predec_and_guard.variants" => {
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
    fn collapses_refcount_predec_guard() {
        let src = cs("void func(void *s) {\n    s32 t;\n    t = M2C_FIELD(s, s32 *, 0x18) - 1;\n    M2C_FIELD(s, s32 *, 0x18) = t;\n    if ((t == 0) && ok()) {\n        free(s);\n    }\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("if ((--M2C_FIELD(s, s32 *, 0x18) == 0) && ok())")));
    }
}
