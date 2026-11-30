//! Rust-only repair: reorder linked-list unlink/advance during traversal.
//!
//! Rewrites `next = cur->next; fn(cur); cur = next;` into `tmp = cur; cur = cur->next; fn(tmp);`
//! (and vice versa), which matches MIPS GCC's register allocation when `cur` is saved before
//! calling the unlink/free helper.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "linked_list_unlink_advance_order",
    families: &["linked_list_unlink_advance_order"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "linked_list_unlink_advance_order";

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

    // Pattern A: `next = cur->next; fn(cur); cur = next;` -> `next = cur; cur = cur->next; fn(next);`
    let pat_a = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})->({IDENT})\s*;\s*({IDENT})\(\2\)\s*;\s*\2\s*=\s*\1\s*;"
    ));
    for m in finditer(&pat_a, clean, part.opening, part.end) {
        let nxt = to_string(group(clean, &m, 1));
        let cur = to_string(group(clean, &m, 2));
        let fld = to_string(group(clean, &m, 3));
        let callee = to_string(group(clean, &m, 4));
        let repl = format!("{nxt} = {cur}; {cur} = {cur}->{fld}; {callee}({nxt});");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    // Pattern B: `tmp = cur; cur = cur->next; fn(tmp);` -> `tmp = cur->next; fn(cur); cur = tmp;`
    let pat_b = re(&format!(
        r"({IDENT})\s*=\s*({IDENT})\s*;\s*\2\s*=\s*\2->({IDENT})\s*;\s*({IDENT})\(\1\)\s*;"
    ));
    for m in finditer(&pat_b, clean, part.opening, part.end) {
        let tmp = to_string(group(clean, &m, 1));
        let cur = to_string(group(clean, &m, 2));
        let fld = to_string(group(clean, &m, 3));
        let callee = to_string(group(clean, &m, 4));
        let repl = format!("{tmp} = {cur}->{fld}; {callee}({cur}); {cur} = {tmp};");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "linked_list_unlink_advance_order.variants" => {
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
    fn reorders_unlink_advance() {
        let src = cs("void func(Node *cur) {\n    Node *next;\n    next = cur->next;\n    free_node(cur);\n    cur = next;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("next = cur; cur = cur->next; free_node(next);")));
    }
}
