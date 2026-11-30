//! Rust-only repair: rewrite `while (arg0 != NULL) { ... arg0 = arg0->next; }`
//! linked-list loops to `for (cur = arg0; cur != NULL; cur = cur->next)` using a
//! local cursor variable to match callee-saved register allocation order.
//!
//! Matches `func_80026488` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "for_loop_cursor_param_copy",
    families: &["for_loop_cursor_param_copy"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "for_loop_cursor_param_copy";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = to_string(&clean[part.opening..part.end]);
    if body.contains("__flc_cur") {
        return vec![];
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match `while (arg0 != NULL) { <body> arg0 = arg0->next; }`
    let pat = re(&format!(
        r"while\s*\(\s*({IDENT})\s*!=\s*(?:NULL|0)\s*\)\s*\{{([\s\S]+?){IDENT}\s*=\s*{IDENT}->({IDENT})\s*;\s*\}}"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let param = to_string(group(clean, &m, 1));
        let inner = to_string(group(clean, &m, 2));
        let next_field = to_string(group(clean, &m, 3));
        let inner_rep = inner.replace(&param, "__flc_cur");
        let repl = cs(&format!(
            "{{ __typeof__({param}) __flc_cur; for (__flc_cur = {param}; __flc_cur != NULL; __flc_cur = __flc_cur->{next_field}) {{{inner_rep}}} }}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_loop_cursor_param_copy.variants" => {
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
    fn rewrites_while_param_to_for_local_cursor() {
        let src = cs(
            "s32 func(Node *arg0) {\n    while (arg0 != NULL) {\n        bar(arg0);\n        arg0 = arg0->next;\n    }\n    return 1;\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| {
            to_string(t).contains("for (__flc_cur = arg0; __flc_cur != NULL; __flc_cur = __flc_cur->next)")
        }));
    }
}
