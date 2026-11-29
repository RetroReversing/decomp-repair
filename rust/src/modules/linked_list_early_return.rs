//! Rust-only repair: linked-list early-return (`beq` vs `beql`) and redundant loop-top reload.
//!
//! 1. m2c lowers `while (cur != NULL) { if (cond) return cur; cur = cur->next; } return NULL;` into
//!    `ret = NULL; if (cur != NULL) { loop_1: if (!cond) { cur = next; ret = NULL; if (cur) goto loop_1; } else { ret = cur; } } return ret;`,
//!    causing GCC 2.7.2 to emit `beql` instead of `beq`. Rewriting to an early-return `while` loop
//!    restores `beq`.
//! 2. In linked-list insertion loops (`var = *ptr; if (var) { loop_1: var = *ptr; if (...) { ptr = var; var = *ptr; if (var) goto loop_1; } }`),
//!    removing the redundant `var = *ptr;` at the top of `loop_1:` fixes the loop back-edge target.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "linked_list_early_return",
    families: &["linked_list_early_return", "linked_list_loop_header_reload"],
    needs: &["source", "name"],
    order: 90,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAM_EARLY: &str = "linked_list_early_return";
const FAM_RELOAD: &str = "linked_list_loop_header_reload";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn invert_cond(cond: &str) -> String {
    let c = cond.trim();
    // Strip one pair of outer parens if balanced.
    let inner = if c.starts_with('(') && c.ends_with(')') {
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in c.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < c.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all { &c[1..c.len() - 1] } else { c }
    } else {
        c
    };
    // Simple top-level relational flip (`!=` -> `==`, `==` -> `!=`, `<` -> `>=`, `<=` -> `>`, `>` -> `<=`, `>=` -> `<`).
    let bytes = inner.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 => {
                for (op, inv) in [("!=", "=="), ("==", "!="), ("<=", ">"), (">=", "<")] {
                    if inner[i..].starts_with(op) {
                        return format!("{} {inv} {}", inner[..i].trim(), inner[i + op.len()..].trim());
                    }
                }
                if bytes[i] == b'<' && bytes.get(i + 1) != Some(&b'<') && bytes.get(i + 1) != Some(&b'=') {
                    return format!("{} >= {}", inner[..i].trim(), inner[i + 1..].trim());
                }
                if bytes[i] == b'>' && bytes.get(i + 1) != Some(&b'>') && bytes.get(i + 1) != Some(&b'=') && (i == 0 || bytes[i - 1] != b'-') {
                    return format!("{} <= {}", inner[..i].trim(), inner[i + 1..].trim());
                }
            }
            _ => {}
        }
        i += 1;
    }
    format!("!({c})")
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |fam: &str, cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(fam), cand));
        }
    };

    // 1. Linked-list search with `ret = NULL; if (cur != NULL) { loop: if (cond) { ... cur = next; ret = NULL; if (cur != NULL) { goto loop; } } else { ret = cur; } } return ret;`
    let early_re = re(&format!(
        r"(?s)([ \t]*)({IDENT})\s*=\s*(?:NULL|0)\s*;\s*if\s*\(\s*({IDENT})\s*!=\s*(?:NULL|0)\s*\)\s*\{{\s*({IDENT}):\s*if\s*\(([^\n]+)\)\s*\{{(.*?)\b\2\s*=\s*(?:NULL|0)\s*;(.*?)if\s*\(\s*\3\s*!=\s*(?:NULL|0)\s*\)\s*\{{\s*goto\s+\4\s*;\s*\}}\s*\}}\s*else\s*\{{\s*\2\s*=\s*\3\s*;\s*\}}\s*\}}\s*return\s+\2\s*;"
    ));
    for m in finditer(&early_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let cur = to_string(group(clean, &m, 3));
        let cond = to_string(group(clean, &m, 5));
        let step_before = to_string(group(clean, &m, 6));
        let step_after = to_string(group(clean, &m, 7));
        let inv = invert_cond(&cond);
        let step = format!("{}\n{}", step_before.trim(), step_after.trim());
        let step = step.trim();
        let replacement = format!(
            "{indent}while ({cur} != NULL) {{\n{indent}    if ({inv}) {{\n{indent}        return {cur};\n{indent}    }}\n{indent}    {step}\n{indent}}}\n{indent}return NULL;"
        );
        push(FAM_EARLY, edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&replacement))]));
    }

    // 2. Redundant `var = *ptr;` at loop header when `var = *ptr;` already precedes `if (var != NULL)`.
    let reload_re = re(&format!(
        r"(?s)({IDENT})\s*=\s*\*({IDENT})\s*;\s*if\s*\(\s*\1\s*!=\s*(?:NULL|0)\s*\)\s*\{{\s*(?:[^\n;]+;\s*)?({IDENT}):\s*(\1\s*=\s*\*\2\s*;)"
    ));
    for m in finditer(&reload_re, clean, part.opening, part.end) {
        let (rs, re_end) = (m[8].unwrap(), m[9].unwrap());
        push(FAM_RELOAD, edit(source, &[(rs, re_end, vec![])]));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "linked_list_early_return.variants" => {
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
    fn rewrites_linked_list_search_to_early_return() {
        let src = cs(
            "void *func(void *arg0, s32 arg1) {\n\
             void *var_a0 = arg0;\n\
             void *var_v0 = NULL;\n\
             if (var_a0 != NULL) {\n\
             loop_1:\n\
                 if (arg1 != M2C_FIELD(var_a0, s32 *, 4)) {\n\
                     var_a0 = M2C_FIELD(var_a0, void **, 0);\n\
                     var_v0 = NULL;\n\
                     if (var_a0 != NULL) {\n\
                         goto loop_1;\n\
                     }\n\
                 } else {\n\
                     var_v0 = var_a0;\n\
                 }\n\
             }\n\
             return var_v0;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| {
            let txt = to_string(t);
            to_string(f) == FAM_EARLY && txt.contains("while (var_a0 != NULL)") && txt.contains("return var_a0;") && txt.contains("arg1 == M2C_FIELD")
        }));
    }

    #[test]
    fn drops_redundant_loop_header_reload() {
        let src = cs(
            "void func(void **arg0, void **arg1) {\n\
             void **var_a1 = arg1;\n\
             void *var_v0 = *var_a1;\n\
             if (var_v0 != NULL) {\n\
             loop_1:\n\
                 var_v0 = *var_a1;\n\
                 if (1) { goto loop_1; }\n\
             }\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_RELOAD && !to_string(t).contains("loop_1:\n    var_v0 = *var_a1;")));
    }
}
