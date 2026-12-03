//! Rust-only repair: a subscript `[(A * K + c) + B]` (a row product, a small constant and a column) regrouped as
//! `[(B + c) + A * K]` and `[A * K + (B + c)]`.
//!
//! GCC folds the constant of a subscript into whichever side the source groups it with, and the grouping decides
//! which register keeps the sum: `name[(row * 0x44 + 1) + col]` adds `row * 0x44 + 1` to `col`, while
//! `name[(col + 1) + row * 0x44]` adds `col + 1` to the row product, the order the game's code used. In a
//! 5,800-instruction N64 menu handler (SN GCC 2.8.1) regrouping two record subscripts took the judge from 7975 to
//! 7480 and then 6895.
//!
//! Children, for every subscript of that shape (A and B plain names, K and c integer literals): all of them
//! regrouped as `(B + c) + A * K`, and all of them as `A * K + (B + c)`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "index_addend_regroup",
    families: &["index_addend_regroup"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "index_addend_regroup";

fn text(slice: &[char]) -> String {
    slice.iter().collect::<String>().trim().to_string()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let number = r"(?:0x[0-9A-Fa-f]+|\d+)";
    let shape = re(&format!(
        r"\[\s*\(\s*(\(\s*[A-Za-z_]\w*\s*\*\s*{number}\s*\)|[A-Za-z_]\w*\s*\*\s*{number})\s*\+\s*({number})\s*\)\s*\+\s*([A-Za-z_]\w*)\s*\]"
    ));
    let matches = finditer(&shape, &part.clean, part.opening + 1, part.end);
    if matches.is_empty() {
        return vec![];
    }
    let mut out = vec![];
    for form in 0..2 {
        let mut edits: Vec<Edit> = vec![];
        for m in &matches {
            let mut product = text(group(&part.source, m, 1));
            if product.starts_with('(') && product.ends_with(')') {
                product = product[1..product.len() - 1].trim().to_string();
            }
            let constant = text(group(&part.source, m, 2));
            let column = text(group(&part.source, m, 3));
            let inner = if form == 0 {
                format!("[({column} + {constant}) + {product}]")
            } else {
                format!("[{product} + ({column} + {constant})]")
            };
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&inner)));
        }
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_addend_regroup.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn regroups_the_column_with_the_constant() {
        let source = "void f(void) {\n    log->name[(row * 0x44 + 1) + col] = 0;\n    t[((r * 4) + 1) + c] = 0x41;\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], "void f(void) {\n    log->name[(col + 1) + row * 0x44] = 0;\n    t[(c + 1) + r * 4] = 0x41;\n}\n");
        assert_eq!(out[1], "void f(void) {\n    log->name[row * 0x44 + (col + 1)] = 0;\n    t[r * 4 + (c + 1)] = 0x41;\n}\n");
    }

    #[test]
    fn leaves_other_subscripts() {
        assert!(texts("void f(void) {\n    t[r * 4 + c] = 0;\n    u[(r + 1) + c] = 0;\n}\n").is_empty());
    }
}
