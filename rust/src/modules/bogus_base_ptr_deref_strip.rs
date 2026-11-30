//! Rust-only repair: strip a spurious `*` dereference on a `__base_D_...` pointer offset.
//!
//! When m2c or a prior rewrite produces `var = (*__base_D_801D4780) + 0x400;`, GCC emits an extra
//! load (`lh $v1, ($v0)`) instead of byte-offset pointer addition `(char *)__base_D_801D4780 + 0x400`
//! (exact 0-score match on A Bug's Life `func_80012488`).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "bogus_base_ptr_deref_strip",
    families: &["bogus_base_ptr_deref_strip"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "bogus_base_ptr_deref_strip";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(r"\(\s*\*\s*(__base_{IDENT})\s*\)\s*\+"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();

    for m in finditer(&pat, clean, part.opening, part.end) {
        let base = to_string(group(clean, &m, 1));
        let cand = edit(
            source,
            &[(m[0].unwrap(), m[1].unwrap(), cs(&format!("(char *){base} +")))],
        );
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "bogus_base_ptr_deref_strip.variants" => {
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
    fn strips_bogus_deref_on_base_ptr() {
        let src = cs(
            "void func(s16 *__base_D_1) {\n    char *p = (*__base_D_1) + 0x400;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("(char *)__base_D_1 + 0x400;")));
    }
}
