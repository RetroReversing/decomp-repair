//! Rust-only repair: shrink an unindexed m2c stack byte array (`char sp10[0x10]`) to a scalar `u8`.
//!
//! When m2c emits `char sp10[0x10];` for a 1-byte out-parameter (e.g. `osContInit`'s `bitpattern`)
//! and `sp10` is only passed as an argument without indexing, replacing it with `u8 sp10;` and
//! passing `&sp10` matches the original stack layout and register allocation.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "stack_array_to_scalar_addr",
    families: &["stack_array_to_scalar_addr"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "stack_array_to_scalar_addr";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_str = to_string(&clean[part.opening..part.end]);
    let decl_re = re(&format!(r"\b(?:char|u8|s8)\s+({IDENT})\s*\[\s*(?:0x[0-9A-Fa-f]+|[0-9]+)\s*\]\s*;"));
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    for m in finditer(&decl_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        // Skip if indexed anywhere after declaration
        let after_decl = &body_str[(m[1].unwrap() - part.opening)..];
        if after_decl.contains(&format!("{var}[")) {
            continue;
        }
        let use_re = re(&format!(r"\b{var}\b"));
        let mut edits: Vec<(usize, usize, Vec<char>)> =
            vec![(m[0].unwrap(), m[1].unwrap(), cs(&format!("u8 {var};")))];
        let mut uses = 0usize;
        for um in finditer(&use_re, clean, m[1].unwrap(), part.end) {
            let start = um[0].unwrap();
            // Don't double-add `&` if already `&var`
            if start > 0 && clean[start - 1] == '&' {
                continue;
            }
            edits.push((start, um[1].unwrap(), cs(&format!("&{var}"))));
            uses += 1;
        }
        if uses > 0 {
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_array_to_scalar_addr.variants" => {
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
    fn shrinks_unindexed_stack_array_to_scalar() {
        let src = cs("void func(void) {\n    char sp10[0x10];\n    osContInit(q, sp10, st);\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("u8 sp10;") && to_string(t).contains("osContInit(q, &sp10, st);")));
    }
}
