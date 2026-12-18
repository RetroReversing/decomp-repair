//! Rust-only repair: retype a `void` callee prototype to `f32`/`f64` and inline its call
//! expression in place of an uninitialized float local read by the immediately following
//! statement (optionally wrapped in `do { ... } while (0);`).
//!
//! When a callee wrapper tail-calls a float-returning function without an explicit `return`,
//! it can be matched as `void`. m2c then drafts a standalone `callee(args);` followed by a
//! statement reading `unset_f0` (or a float local such as `sp24` that is only assigned later
//! in the function). Retyping the callee and substituting the call expression across all such
//! call sites recovers the direct `$f0` use in one step.
use std::collections::{HashMap, HashSet};

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "void_call_float_return_inline",
    families: &["void_call_float_return_inline"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "void_call_float_return_inline";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn replace_whole_ident(text: &str, ident: &str, replacement: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let pat = re(&format!(r"\b{ident}\b"));
    let matches = finditer(&pat, &chars, 0, chars.len());
    if matches.is_empty() {
        return text.to_string();
    }
    let edits: Vec<(usize, usize, Vec<char>)> = matches
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap(), cs(replacement)))
        .collect();
    to_string(&edit(&chars, &edits))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fn_name = to_string(name);
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Collect declared float locals (`f32`/`f64`) and their first assignment / address-take.
    let decl_re = re(&format!(r"\b(f32|f64)\s+({IDENT})\s*;"));
    let mut float_locals: Vec<(String, String, usize, Option<usize>)> = vec![];
    let mut seen_locals = HashSet::new();
    for dm in finditer(&decl_re, clean, part.opening, part.end) {
        let fty = to_string(group(clean, &dm, 1));
        let var = to_string(group(clean, &dm, 2));
        let decl_end = dm[1].unwrap();
        if !seen_locals.insert(var.clone()) {
            continue;
        }
        let assign_re = re(&format!(
            r"(?:&\s*{var}\b|\b{var}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=))"
        ));
        let first_write = finditer(&assign_re, clean, decl_end, part.end)
            .into_iter()
            .next()
            .and_then(|m| m[0]);
        float_locals.push((fty, var, decl_end, first_write));
    }
    if float_locals.is_empty() {
        return out;
    }

    // 2. Find `void` callee prototypes before the function definition.
    let proto_re = re(&format!(r"\b(?:extern\s+)?(void)\s+({IDENT})\s*\([^;\n]*\)\s*;"));
    for pm in finditer(&proto_re, clean, 0, part.opening) {
        let void_start = pm[2].unwrap();
        let void_end = pm[3].unwrap();
        let callee = to_string(group(clean, &pm, 2));
        if callee == fn_name {
            continue;
        }

        // Count all calls to `callee` in the function body.
        let any_call_re = re(&format!(r"\b{callee}\s*\("));
        let total_calls = finditer(&any_call_re, clean, part.opening, part.end).len();
        if total_calls == 0 {
            continue;
        }

        // Match standalone `callee(args);` followed on the next line by a statement
        // (optionally wrapped in `do { ... } while (0);`).
        let pair_re = re_m(&format!(
            r"^([ \t]*)\b{callee}\s*\(([^\n;]*)\)\s*;\s*\n([ \t]*)(?:do\s*\{{\s*)?([^;\n]+;)(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?[ \t]*$"
        ));
        let pairs = finditer(&pair_re, clean, part.opening, part.end);
        if pairs.len() != total_calls {
            continue;
        }

        // Find uninitialized float locals read by every matched following statement.
        let mut counts: HashMap<String, usize> = HashMap::new();
        let mut local_type: HashMap<String, String> = HashMap::new();
        for cm in &pairs {
            let call_start = cm[0].unwrap();
            let stmt_start = cm[8].unwrap();
            let stmt_end = cm[9].unwrap();
            let stmt_slice = &clean[stmt_start..stmt_end];
            let stmt_str = to_string(stmt_slice);

            for (fty, var, decl_end, first_write) in &float_locals {
                if *decl_end >= call_start {
                    continue;
                }
                if let Some(wpos) = first_write {
                    if *wpos <= call_start {
                        continue;
                    }
                }
                // Check that `var` appears on the RHS (or anywhere if not a simple assignment to `var`).
                let var_re = re(&format!(r"\b{var}\b"));
                let rhs_text = match stmt_str.find('=') {
                    Some(eq) if !stmt_str[eq..].starts_with("==") => &stmt_str[eq + 1..],
                    _ => &stmt_str,
                };
                let rhs_chars: Vec<char> = rhs_text.chars().collect();
                if !finditer(&var_re, &rhs_chars, 0, rhs_chars.len()).is_empty() {
                    *counts.entry(var.clone()).or_insert(0) += 1;
                    local_type.entry(var.clone()).or_insert_with(|| fty.clone());
                }
            }
        }

        for (fty, var, _, _) in &float_locals {
            if counts.get(var).copied().unwrap_or(0) != pairs.len() {
                continue;
            }
            let mut edits = vec![(void_start, void_end, cs(fty))];
            for cm in &pairs {
                let cargs = to_string(group(clean, cm, 2));
                let next_indent = to_string(group(clean, cm, 3));
                let stmt_str = to_string(group(clean, cm, 4));
                let call_expr = format!("{callee}({cargs})");
                let rewritten = replace_whole_ident(&stmt_str, var, &call_expr);
                edits.push((
                    cm[0].unwrap(),
                    cm[1].unwrap(),
                    cs(&format!("{next_indent}{rewritten}")),
                ));
            }
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "void_call_float_return_inline.variants" => {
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
    fn inlines_multiple_void_calls_into_uninit_float_local_reads() {
        let src = cs(
            "void func_80318194(void *);\n\
             void func(void *arg0, f32 x) {\n\
                 f32 sp24;\n\
                 if (x < 500.0f) {\n\
                     func_80318194(arg0);\n\
                     *(f32 *)arg0 = (f32) (sp24 + 100.0f);\n\
                 } else {\n\
                     func_80318194(arg0);\n\
                     do { *(f32 *)arg0 = (f32) (sp24 + x + 100.0f); } while (0);\n\
                 }\n\
                 sp24 = 1.0f;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("f32 func_80318194(void *);"));
        assert!(out.contains("*(f32 *)arg0 = (f32) (func_80318194(arg0) + 100.0f);"));
        assert!(out.contains("*(f32 *)arg0 = (f32) (func_80318194(arg0) + x + 100.0f);"));
        assert!(!out.contains("do {"));
        assert!(out.contains("sp24 = 1.0f;"));
    }

    #[test]
    fn skips_float_local_already_initialized_before_call() {
        let src = cs(
            "void func_80318194(void *);\n\
             void func(void *arg0) {\n\
                 f32 sp24;\n\
                 sp24 = 2.0f;\n\
                 func_80318194(arg0);\n\
                 *(f32 *)arg0 = sp24 + 100.0f;\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.is_empty());
    }
}
