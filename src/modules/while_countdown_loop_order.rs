//! Rust-only repair: collapse m2c's inverted `goto loop_tail; loop_tail: t -= step;
//! loop: if (!(cond)) { ... } else { body; goto loop_tail; }` into
//! `while (cond) { body; t -= step; }`.
//!
//! Matches `func_8000A948` under `gcc-2.7.2-kmc -O2 -g`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "while_countdown_loop_order",
    families: &["while_countdown_loop_order"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "while_countdown_loop_order";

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

    // Match `goto L_entry; L_tail: STEP; L_entry: if (!(COND)) { AFTER } else { BODY; goto L_tail; }`
    let pat = re(&format!(
        r"goto\s+({IDENT})\s*;\s*({IDENT})\s*:\s*([^\n;]+;)\s*({IDENT})\s*:\s*if\s*\(\s*!\s*\(([^\n]+?)\)\s*\)\s*\{{([\s\S]+?)\}}\s*else\s*\{{([\s\S]+?)goto\s+({IDENT})\s*;\s*\}}"
    ));
    for m in finditer(&pat, clean, part.opening, part.end) {
        let entry1 = to_string(group(clean, &m, 1));
        let tail1 = to_string(group(clean, &m, 2));
        let step = to_string(group(clean, &m, 3));
        let entry2 = to_string(group(clean, &m, 4));
        let cond = to_string(group(clean, &m, 5));
        let after = to_string(group(clean, &m, 6));
        let body = to_string(group(clean, &m, 7));
        let tail2 = to_string(group(clean, &m, 8));
        if entry1 != entry2 || tail1 != tail2 {
            continue;
        }
        let repl = cs(&format!(
            "while ({cond}) {{{body}\n        {step}\n    }}{after}"
        ));
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), repl)]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "while_countdown_loop_order.variants" => {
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
    fn collapses_inverted_goto_countdown_to_while() {
        let src = cs(
            "void func(s32 t, s32 flag) {\n    goto L3;\nL3_tail:\n    t -= 1;\nL3:\n    if (!((t > 0) && (flag == 0))) {\n        done();\n    } else {\n        tick();\n        goto L3_tail;\n    }\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res
            .iter()
            .any(|(_, t)| to_string(t).contains("while ((t > 0) && (flag == 0))")));
    }
}
