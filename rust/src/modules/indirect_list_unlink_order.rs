//! Rust-only repair: flip equality comparison operands (`a == b` <-> `b == a`)
//! inside pointer-to-pointer linked-list unlink/search loops.
//!
//! In GCC 2.7.2, `if ((*arg0)->data == arg1)` emits `bnel $v0, $a1`, whereas
//! `if (arg1 == (*arg0)->data)` emits `bnel $a1, $v0` (matching target exactly).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "indirect_list_unlink_order",
    families: &["indirect_list_unlink_order"],
    needs: &["source", "name"],
    order: 88,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "indirect_list_unlink_order";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if !body.contains("while") && !body.contains("goto") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Flip `if (LHS == RHS)` / `if (LHS != RHS)` where one side is a simple identifier
    // and the other side is a dereference or field access.
    let cmp_re = re(r"\bif\s*\(\s*([^;&|=\n]+?)\s*(==|!=)\s*([^;&|=\n]+?)\s*\)\s*\{");
    let simple_id = re(&format!(r"^{IDENT}$"));
    for m in finditer(&cmp_re, clean, part.opening, part.end) {
        let lhs = to_string(group(clean, &m, 1)).trim().to_string();
        let op = to_string(group(clean, &m, 2));
        let rhs = to_string(group(clean, &m, 3)).trim().to_string();
        if lhs == rhs || lhs == "NULL" || rhs == "NULL" || lhs == "0" || rhs == "0" {
            continue;
        }
        let lhs_simple = !finditer(&simple_id, &cs(&lhs), 0, lhs.len()).is_empty();
        let rhs_simple = !finditer(&simple_id, &cs(&rhs), 0, rhs.len()).is_empty();
        if lhs_simple == rhs_simple {
            continue;
        }
        let repl = cs(&format!("if ({rhs} {op} {lhs}) {{"));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "indirect_list_unlink_order.variants" => {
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
    fn flips_list_unlink_equality_operands() {
        let src = cs(
            "void *func(Node **arg0, void *arg1) {\n    while (*arg0 != NULL) {\n        if ((*arg0)->data == arg1) {\n            return *arg0;\n        }\n        arg0 = &(*arg0)->next;\n    }\n    return NULL;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| to_string(t).contains("if (arg1 == (*arg0)->data)")));
    }
}
