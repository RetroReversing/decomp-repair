//! Rust-only repair: a returned element address written through the element's first member.
//!
//! ```text
//! return (u8 *) &p->rows[i];     ->     return (u8 *) &p->rows[i].first;
//! ```
//!
//! The same address, and IDO -O1 generates other code later in the function for it (an N64 voice allocator of 336
//! instructions: 1580 with `&p->rows[i]`, `p->rows + i` or the offset written out with `sizeof`, 0 with `.first`; the
//! compiler's reason is not known). `first` is the member at offset 0 of the record `rows` is an array of, read from
//! the typedefs in the source.
//!
//! Children: each such return alone, then all of them.
use super::escape;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "returned_element_first_member";
const LIMIT: usize = 6;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 1000,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn text(s: &[char]) -> String {
    s.iter().collect()
}

/// The members of `typedef struct [tag] { .. } kind;` (no record written in place inside it).
fn members(clean: &[char], kind: &str) -> Option<Text> {
    let pattern = re(&format!(r"\btypedef\s+struct\s*(?:[A-Za-z_]\w*\s*)?\{{([^{{}}]*)\}}\s*{kind}\s*;"));
    let m = finditer(&pattern, clean, 0, clean.len()).first().cloned()?;
    Some(clean[m[2]?..m[3]?].to_vec())
}

/// The type name a variable or member `name` is declared with in `scope`, as `T name`, `T *name` or `T name[..]`.
fn declared(scope: &[char], name: &str, shape: &str) -> Option<String> {
    let pattern = re(&format!(r"\b([A-Za-z_]\w*)\s*{shape}{name}\b"));
    finditer(&pattern, scope, 0, scope.len())
        .iter()
        .map(|m| text(&scope[m[2].unwrap()..m[3].unwrap()]))
        .find(|t| !["return", "struct"].contains(&t.as_str()))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let n: String = escape(name).iter().collect();
    let Some(head) = finditer(&re(&format!(r"\b{n}\s*\(")), clean, 0, part.opening).pop() else { return vec![] };
    let own = &clean[head[0].unwrap()..part.end];
    let returned = re(r"\breturn\s*\(\s*[A-Za-z_]\w*\s*\*+\s*\)\s*\(?\s*&\s*([A-Za-z_]\w*)\s*->\s*([A-Za-z_]\w*)\s*\[[^\[\]]*\]\s*(?=\)?\s*;)");
    let mut edits: Vec<Edit> = vec![];
    for m in finditer(&returned, clean, part.opening, part.end) {
        let part_of = |k: usize| text(&clean[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]);
        let (pointer, array) = (part_of(1), part_of(2));
        let Some(record) = declared(own, &pointer, r"\*\s*").and_then(|t| members(clean, &t)) else { continue };
        let Some(element) = declared(&record, &array, r"\s").and_then(|t| members(clean, &t)) else { continue };
        let first = re(r"^\s*(?:(?:const|volatile|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[\s*]+([A-Za-z_]\w*)\s*(?:\[[^\]]*\])?\s*;");
        let Some(f) = first.match_at(&element, 0) else { continue };
        let member = text(&element[f[2].unwrap()..f[3].unwrap()]);
        edits.push((m[1].unwrap(), m[1].unwrap(), cs(&format!(".{member}"))));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for one in edits.iter().take(LIMIT) {
        out.push((cs(FAMILY), edit(source, std::slice::from_ref(one))));
    }
    if edits.len() > 1 {
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_element_first_member.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct {\n    s32 first;\n    s32 b;\n} Row;\ntypedef struct {\n    s32 a;\n    Row rows[4];\n} Pool;\nu8 *f(Pool *p, s32 i, s32 j) {\n    if (i) {\n        return (u8 *) &p->rows[i];\n    }\n    return (u8 *) &p->rows[j];\n}\n";

    #[test]
    fn adds_the_first_member_to_each_return_and_to_all() {
        let out: Vec<String> = variants(&cs(SOURCE), &cs("f")).iter().map(|(_, t)| text(t)).collect();
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("&p->rows[i].first;") && out[0].contains("&p->rows[j];"), "{}", out[0]);
        assert!(out[2].contains("&p->rows[i].first;") && out[2].contains("&p->rows[j].first;"), "{}", out[2]);
        assert!(variants(&cs(&SOURCE.replace("Row rows[4];", "s32 rows[4];")), &cs("f")).is_empty());
    }
}
