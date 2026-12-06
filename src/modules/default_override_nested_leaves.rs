//! Rust-only repair: a local set to a constant, overwritten under one test and again under a second test nested in
//! the first, then stored once, written as the if/else tree that stores the right constant in every leaf.
//!
//! m2c writes a three-way choice as `v = A; if (c1) { v = B; if (c2) { v = C; } } G = v;`. The original code
//! stored in each branch, so no register held the local across the tests: with the local the allocator gave it a
//! register of its own ($v1) where the target reuses the one the global's address load needs ($v0). A stalled
//! near-match under `-g` (four register rows) became exact once the three stores were written out. The
//! single-level form is `override_store_split`; this is the two-deep one, with the local gone.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "default_override_nested_leaves",
    families: &["default_override_nested_leaves"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "default_override_nested_leaves";
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uU]?";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn word_count(body: &[char], word: &str) -> usize {
    let pat = re(&format!(r"(?<![\w.>]){}(?!\w)", word));
    pat.find_all(body).len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let pat = re(&format!(
        r"({IDENT})\s*=\s*({LITERAL})\s*;\s*if\s*\(([^{{}};]*)\)\s*\{{\s*\1\s*=\s*({LITERAL})\s*;\s*if\s*\(([^{{}};]*)\)\s*\{{\s*\1\s*=\s*({LITERAL})\s*;\s*\}}\s*\}}\s*([^;{{}}=!<>]+?)\s*=\s*\1\s*;"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let local = to_string(group(clean, &m, 1));
        let (a, c1) = (to_string(group(clean, &m, 2)), to_string(group(clean, &m, 3)));
        let (b, c2) = (to_string(group(clean, &m, 4)), to_string(group(clean, &m, 5)));
        let (c, dest) = (to_string(group(clean, &m, 6)), to_string(group(clean, &m, 7)));
        // The local must exist only for this choice: its declaration (if any) plus the four uses.
        let uses = word_count(&clean[part.opening..part.end], &local);
        if uses != 4 && uses != 5 {
            continue;
        }
        let start = m[0].unwrap();
        let line = source[..start].iter().rposition(|&ch| ch == '\n').map_or(0, |p| p + 1);
        let indent: String = source[line..start].iter().take_while(|ch| **ch == ' ' || **ch == '\t').collect();
        let i1 = format!("{indent}    ");
        let i2 = format!("{indent}        ");
        let tree = format!(
            "if ({c1}) {{\n{i1}if ({c2}) {{\n{i2}{dest} = {c};\n{i1}}} else {{\n{i2}{dest} = {b};\n{i1}}}\n{indent}}} else {{\n{i1}{dest} = {a};\n{indent}}}",
            dest = dest.trim(),
        );
        let mut edits = vec![(start, m[1].unwrap(), cs(&tree))];
        if uses == 5 {
            let decl = re(&format!(r"\n[ \t]*[A-Za-z_][\w \t*]*[ \t*]{}[ \t]*;[ \t]*(?=\n)", local));
            if let Some(d) = finditer(&decl, clean, part.opening, start).first() {
                edits.insert(0, (d[0].unwrap(), d[1].unwrap(), vec![]));
            } else {
                continue;
            }
        }
        let cand = edit(source, &edits);
        if cand != source {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "default_override_nested_leaves.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "extern s16 G;\nextern s16 H;\n\nvoid func(void *p) {\n    f32 a;\n    f32 b;\n    s16 v;\n\n    v = 1;\n    if ((a == b) && (M2C_FIELD(p, f32 *, 0xA8) == b)) {\n        v = 2;\n        if (H == 0) {\n            v = 1;\n        }\n    }\n    G = v;\n}\n";

    #[test]
    fn writes_the_three_leaves() {
        let res = variants(&cs(SRC), &cs("func"));
        assert_eq!(res.len(), 1);
        let t = to_string(&res[0].1);
        assert!(t.contains("if ((a == b) && (M2C_FIELD(p, f32 *, 0xA8) == b)) {\n        if (H == 0) {\n            G = 1;\n        } else {\n            G = 2;\n        }\n    } else {\n        G = 1;\n    }"), "{t}");
        assert!(!t.contains("s16 v;"), "{t}");
        assert!(!t.contains("v = "), "{t}");
    }

    #[test]
    fn keeps_a_local_used_elsewhere() {
        let src = SRC.replace("    G = v;\n}", "    G = v;\n    H = v;\n}");
        assert!(variants(&cs(&src), &cs("func")).is_empty());
    }
}
