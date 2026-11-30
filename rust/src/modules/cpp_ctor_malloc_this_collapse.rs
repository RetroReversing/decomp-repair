//! Rust-only repair: collapse bloated C++ constructor `this`-pointer aliases (`arg0_in` / `arg0` /
//! `var_a0` / `temp_v0` / `do { ... } while (0);` / `__base_D_...`) back into the idiomatic
//! `if (arg0 != NULL || (arg0 = Malloc(SZ)) != NULL) { ... } return arg0;` form.
//!
//! Eliminates the extra 8-byte stack spill in IDO 7.1 (`-0x20` -> `-0x18`), matching Deep-Permuter-
//! exhausted C++ constructors in Aero Fighters Assault (`func_80293134`, `func_80294680`,
//! `func_802D36F0`, `func_802E8BA8`) to score 0.
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cpp_ctor_malloc_this_collapse",
    families: &["cpp_ctor_malloc_this_collapse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cpp_ctor_malloc_this_collapse";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let src_str = to_string(source);
    if !src_str.contains("arg0_in") || !src_str.contains("var_a0 != NULL") {
        return vec![];
    }

    let clean = &part.clean;
    let if_re = re(&format!(
        r"do\s*\{{\s*arg0\s*=\s*arg0_in\s*;\s*arg0_in\s*=\s*0\s*;\s*var_a0\s*=\s*arg0\s*;\s*if\s*\(\(var_a0\s*!=\s*NULL\)\s*\|\|\s*\(\(temp_v0\s*=\s*({IDENT}\([^)]+\)),\s*var_a0\s*=\s*temp_v0,\s*temp_v0\s*!=\s*NULL\)\)\)\s*\{{\s*arg0\s*=\s*var_a0\s*;"
    ));

    let Some(m) = finditer(&if_re, clean, part.opening, part.end).into_iter().next() else {
        return vec![];
    };
    let malloc_call = to_string(group(clean, &m, 1));
    let repl_head = format!("if (arg0 != NULL || (arg0 = {malloc_call}) != NULL) {{");
    let step1 = to_string(&edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl_head))]));

    let mut lines = Vec::new();
    for line in step1.lines() {
        let t = line.trim();
        if t == "void * arg0;"
            || t == "void *arg0;"
            || t == "void *temp_v0;"
            || t == "void *var_a0;"
            || (t.starts_with("s32 *__base_") && t.ends_with(';'))
            || (t.starts_with("u32 *__base_") && t.ends_with(';'))
            || (t.starts_with("void *__base_") && t.ends_with(';'))
        {
            continue;
        }
        let mut l = line.replace("(void *arg0_in)", "(void *arg0)");
        l = l.replace("var_a0 = arg0; ", "");
        l = l.replace("var_a0 = arg0;", "");
        l = l.replace("var_a0", "arg0");
        l = l.replace("if (1) { }", "");
        lines.push(l);
    }
    let mut rebuilt = lines.join("\n");
    if src_str.ends_with('\n') {
        rebuilt.push('\n');
    }

    // Inline `__base_SYM = &SYM;` and `__base_SYM`
    let base_re = re(&format!(r"__base_({IDENT})\s*=\s*&\1\s*;\s*"));
    let r_chars = cs(&rebuilt);
    let mut base_syms = vec![];
    let mut edits = vec![];
    for bm in finditer(&base_re, &r_chars, 0, r_chars.len()) {
        base_syms.push(to_string(group(&r_chars, &bm, 1)));
        edits.push((bm[0].unwrap(), bm[1].unwrap(), vec![]));
    }
    if !edits.is_empty() {
        rebuilt = to_string(&edit(&r_chars, &edits));
        for sym in base_syms {
            rebuilt = rebuilt.replace(&format!("__base_{sym}"), &format!("&{sym}"));
        }
    }

    // Strip trailing `} while (0);` after `return arg0;`
    let tail_re = re(r"return\s+arg0\s*;\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    let r2 = cs(&rebuilt);
    if let Some(tm) = finditer(&tail_re, &r2, 0, r2.len()).into_iter().next() {
        rebuilt = to_string(&edit(&r2, &[(tm[0].unwrap(), tm[1].unwrap(), cs("return arg0;"))]));
    }

    let cand = cs(&rebuilt);
    let mut out = vec![];
    let mut seen = HashSet::new();
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cpp_ctor_malloc_this_collapse.variants" => {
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
    fn collapses_cpp_ctor_malloc_this() {
        let src = cs(
            "void *func(void *arg0_in) {\n    s32 *__base_D_80342D50;\n    void * arg0;\n    void *temp_v0;\n    void *var_a0;\n    do {\n        arg0 = arg0_in;\n        arg0_in = 0; var_a0 = arg0;\n        if ((var_a0 != NULL) || ((temp_v0 = SystemHeap_Malloc(0x110), var_a0 = temp_v0, temp_v0 != NULL))) {\n            arg0 = var_a0;\n            base_ctor(var_a0);\n            var_a0 = arg0;\n            __base_D_80342D50 = &D_80342D50;\n            *(s32 **)arg0 = __base_D_80342D50;\n        }\n        return var_a0;\n    } while (0);\n}\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("void *func(void *arg0)"));
        assert!(out.contains("if (arg0 != NULL || (arg0 = SystemHeap_Malloc(0x110)) != NULL)"));
        assert!(out.contains("*(s32 **)arg0 = &D_80342D50;"));
        assert!(!out.contains("while (0)"));
    }
}
