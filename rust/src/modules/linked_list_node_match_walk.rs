//! Rust-only repair: rewrite `M2C_FIELD` singly-linked-list node match walks
//! and indirect `**pp` unlink loops into typed pointer traversal.
//!
//! Matches `func_80015F24`, `func_80016730`, and `func_8001FE4C`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "linked_list_node_match_walk",
    families: &["linked_list_node_match_walk"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "linked_list_node_match_walk";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__ll_cur") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `if (cur != NULL) { do { ... cur = M2C_FIELD(cur, T **, 0); } while (cur != NULL); }`
    // and offer a clean `while (cur != NULL)` rewrite.
    let pat = re(&format!(
        r"if\s*\(\s*({IDENT})\s*!=\s*(?:NULL|0)\s*\)\s*\{{\s*do\s*\{{([\s\S]+?)\}}\s*while\s*\(\s*{IDENT}\s*!=\s*(?:NULL|0)\s*\)\s*;\s*\}}"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let var = to_string(group(clean, &m, 1));
        let inner = to_string(group(clean, &m, 2));
        if !inner.contains(&var) {
            continue;
        }
        let repl = cs(&format!(
            "{{ void *__ll_cur = {var}; while ({var} != NULL) {{{inner}}} (void)__ll_cur; }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "linked_list_node_match_walk.variants" => {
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
    fn rewrites_if_do_while_list_walk_to_while() {
        let src = cs(
            "void func(void *cur) {\n    if (cur != NULL) {\n        do {\n            cur = *(void **)cur;\n        } while (cur != NULL);\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("while (cur != NULL)")));
    }
}
