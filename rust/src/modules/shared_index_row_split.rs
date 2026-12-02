//! Rust-only repair: two tables indexed by one local, one of them two-dimensional, written as the row loads first.
//!
//! m2c reads `k = o->type; y = B[k]; x = &A[k][j];` through one index local, so cse builds `B + k*4` first and the
//! row of `A` after it. A 537-instruction collision response (SN64 GCC 2.8.1, `-O2 -mfp32`) had `A`'s row base set up
//! before `B`'s (`lui A; ... lui B` sharing one `sll k,2`) and only matched as
//! `xr = A[o->type]; y = B[o->type]; x = &xr[j];` (2674 -> 0 with its other edits; the index kept in a local was 850
//! against 630). Children: the row split and reordered, and the same with the index local written out at its uses.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "shared_index_row_split",
    families: &["shared_index_row_split"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "shared_index_row_split";
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn count_word(text: &str, word: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    finditer(&re(&format!(r"(?<![\w.>]){word}\b")), &chars, 0, chars.len()).len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let body = s(&clean[part.opening..part.end]);
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen = std::collections::HashSet::new();
    // k = EXPR; then the 1-D read and the 2-D address on the next two lines, in either order.
    let index = format!(r"^([ \t]*)((?:s|u)(?:8|16|32)|int|unsigned(?:\s+int)?)\s+({IDENT})\s*=\s*([^;\n]+);[ \t]*\n");
    let one = format!(r"[ \t]*({IDENT}\s*\*\s*)({IDENT})\s*=\s*({IDENT})\[\s*(\3)\s*\]\s*;[ \t]*\n");
    let two = format!(r"[ \t]*({IDENT})\s*\*\s*({IDENT})\s*=\s*&\s*({IDENT})\[\s*(\3)\s*\]\[([^\n;]+)\]\s*;[ \t]*\n");
    for (pattern, one_first) in [(format!("{index}{one}{two}"), true), (format!("{index}{two}{one}"), false)] {
        for m in finditer(&re_m(&pattern), clean, part.opening, part.end) {
            let g = |k: usize| -> String { s(&source[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]) };
            let (indent, k_name, expr) = (g(1), g(3), g(4).trim().to_string());
            let (y_decl, y_name, b_table, x_type, x_name, a_table, col) = if one_first {
                (g(5), g(6), g(7), g(9), g(10), g(11), g(13))
            } else {
                (g(10), g(11), g(12), g(5), g(6), g(7), g(9))
            };
            // the index local is read only by these two lines
            if count_word(&body, &k_name) != 3 {
                continue;
            }
            let row = format!("{x_name}Row");
            if count_word(&body, &row) != 0 {
                continue;
            }
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            for inline in [false, true] {
                let k = if inline { expr.clone() } else { k_name.clone() };
                let mut text = String::new();
                if !inline {
                    text.push_str(&format!("{indent}{} {k_name} = {expr};\n", g(2)));
                }
                text.push_str(&format!("{indent}{x_type} *{row} = {a_table}[{k}];\n"));
                text.push_str(&format!("{indent}{y_decl}{y_name} = {b_table}[{k}];\n"));
                text.push_str(&format!("{indent}{x_type} *{x_name} = &{row}[{}];\n", col.trim()));
                let cand = edit(source, &[(start, end, cs(&text))]);
                if cand != source && seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_index_row_split.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(Obj *o, s32 i) {\n    s32 type = o->type;\n    Vert *verts = gVerts[type];\n    Tri *tri = &gTris[type][gHits[i].tri];\n    use(verts, tri);\n}\n";

    #[test]
    fn splits_the_row_before_the_other_table() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let kept = s(&res[0].1);
        assert!(kept.contains("    s32 type = o->type;\n    Tri *triRow = gTris[type];\n    Vert *verts = gVerts[type];\n    Tri *tri = &triRow[gHits[i].tri];\n"), "{kept}");
    }

    #[test]
    fn writes_the_index_out() {
        let res = variants(&cs(SRC), &cs("f"));
        let inl = s(&res[1].1);
        assert!(inl.contains("    Tri *triRow = gTris[o->type];\n    Vert *verts = gVerts[o->type];\n    Tri *tri = &triRow[gHits[i].tri];\n"), "{inl}");
        assert!(!inl.contains("s32 type"), "{inl}");
    }

    #[test]
    fn keeps_an_index_read_elsewhere() {
        let src = "void f(Obj *o, s32 i) {\n    s32 type = o->type;\n    Vert *verts = gVerts[type];\n    Tri *tri = &gTris[type][gHits[i].tri];\n    use(verts, tri, type);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
