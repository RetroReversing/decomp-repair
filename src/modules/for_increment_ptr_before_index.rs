//! Rust-only repair: swap `i++, p++` <-> `p++, i++` in `for` loop increment
//! clauses to match pointer-before-counter instruction scheduling.
//!
//! Matches `func_8001F2C4` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_increment_ptr_before_index",
    families: &["for_increment_ptr_before_index"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_increment_ptr_before_index";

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

    // Match `; a++, b++)` inside a `for` header
    let pat = re(&format!(
        r";\s*({IDENT}\s*(?:\+\+|\+=\s*(?:0x[0-9A-Fa-f]+|\d+)))\s*,\s*({IDENT}\s*(?:\+\+|\+=\s*(?:0x[0-9A-Fa-f]+|\d+)))\s*\)"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let first = to_string(group(clean, &m, 1));
        let second = to_string(group(clean, &m, 2));
        let repl = cs(&format!("; {second}, {first})"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_increment_ptr_before_index.variants" => {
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
    fn swaps_for_loop_comma_increments() {
        let src = cs(
            "void func(s32 n, s32 *b) {\n    s32 i;\n    for (i = 0; i < n; i++, b++) {\n        *b = i;\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("; b++, i++)")));
    }
}
