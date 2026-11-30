//! Rust-only repair: restore a clobbered double global-cursor advance (`temp = ptr + 2; temp = ptr + 1; G = temp; G = temp;`)
//! back into two distinct byte-cursor advances (`G = ptr + 1; G = ptr + 2;`).
//!
//! When an earlier repair collapses two `*D_cursor++` advances into duplicate `temp = ptr + 1; G = temp;`,
//! the second `+2` store is lost (`func_8002BDDC` in A Bug's Life). Restoring both stores recovers
//! the exact cursor progression.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "double_cursor_postinc_restore",
    families: &["double_cursor_postinc_restore"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "double_cursor_postinc_restore";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;

    let pat = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*\+\s*2\s*;\s*\1\s*=\s*\2\s*\+\s*1\s*;\s*({IDENT})\s*=\s*\1\s*;\s*\3\s*=\s*\1\s*;"
    ));

    let mut out = vec![];
    let mut seen = HashSet::new();
    for m in finditer(&pat, clean, part.opening, part.end) {
        let ptr = to_string(group(clean, &m, 2));
        let glob = to_string(group(clean, &m, 3));
        let replacement = format!("{glob} = {ptr} + 1;\n        {glob} = {ptr} + 2;");
        let cand = edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&replacement))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "double_cursor_postinc_restore.variants" => {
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
    fn restores_double_cursor_postinc() {
        let src = cs(
            "extern void *D_801BE0DC;\nvoid func(void) {\n    void *p = D_801BE0DC;\n    void *t;\n    t = p + 2;\n    t = p + 1;\n    D_801BE0DC = t;\n    D_801BE0DC = t;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("D_801BE0DC = p + 1;"));
        assert!(out.contains("D_801BE0DC = p + 2;"));
    }
}
