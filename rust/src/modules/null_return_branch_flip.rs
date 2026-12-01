//! Flip `if (p == NULL) { return 0; } <stmt>; return 1;` into
//! `if (p != NULL) { <stmt>; return 1; } return 0;`.
//!
//! Under `gcc-2.7.2-kmc -O2 -g`, the early-return-on-NULL shape emits
//! `beql $v0, $zero, ...; move $v0, $zero`, whereas the inverted shape emits
//! `bnel $v0, $zero, ...; ...; j ...; move $v0, $zero` (observed in
//! `func_80026364`).

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "null_return_branch_flip",
    families: &["null_return_branch_flip"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)if\s*\(\s*([A-Za-z_][A-Za-z0-9_]*)\s*==\s*(NULL|0)\s*\)\s*\{\s*return\s+([^;{}\n]+);\s*\}\s*\n([ \t]*[^;{}\n]+;)\s*\n[ \t]*return\s+([^;{}\n]+);",
    );

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let Some(start) = m[0] else { continue };
        let Some(end) = m[1] else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let var: String = group(source, &m, 2).iter().collect();
        let null_lit: String = group(source, &m, 3).iter().collect();
        let early_ret: String = group(source, &m, 4).iter().collect();
        let stmt: String = group(source, &m, 5).iter().collect();
        let tail_ret: String = group(source, &m, 6).iter().collect();

        let replacement: Vec<char> = format!(
            "{indent}if ({var} != {null_lit}) {{\n{indent}    {}\n{indent}    return {tail_ret};\n{indent}}}\n{indent}return {early_ret};",
            stmt.trim()
        )
        .chars()
        .collect();

        let mut candidate = Vec::with_capacity(source.len() + 32);
        candidate.extend_from_slice(&source[..start]);
        candidate.extend_from_slice(&replacement);
        candidate.extend_from_slice(&source[end..]);
        if candidate != source {
            out.push((cs("null_return_branch_flip"), candidate));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "null_return_branch_flip.variants" => {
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
    fn flips_null_early_return_block() {
        let src: Vec<char> = "\
s32 func_80026364(void **arg1, void *sp10) {
    if (sp10 == NULL) {
        return 0;
    }
    *arg1 = sp10;
    return 1;
}
"
        .chars()
        .collect();
        let out = variants(&src, &cs("func_80026364"));
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].0, cs("null_return_branch_flip"));
        let txt: String = out[0].1.iter().collect();
        assert!(txt.contains("if (sp10 != NULL) {"));
        assert!(txt.contains("*arg1 = sp10;"));
        assert!(txt.contains("return 1;"));
        assert!(txt.contains("return 0;"));
    }
}
