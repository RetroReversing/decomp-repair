//! Rust-only repair: hoist a global-pointer store to replace an early pointer local and reload
//! the stored slot through a block-scoped pointer at its later dereference.
//!
//! Under IDO `-O2` (5.3 and 7.1), holding an early global pointer in a function-scope local
//! (`void *t6; t6 = (void *)G; ... *(void **)arg0 = t6; ... *(s32 *)((s8 *)t6 + off)`) causes
//! the allocator to assign that local to `$v0` instead of the expression-temp ring (`$t6`),
//! shifting every subsequent temp register by one. Hoisting `*(void **)arg0 = (void *)G;` to
//! the init position lets IDO allocate the global load in `$t6` while still scheduling the
//! store after intervening non-aliasing stores, and reading the field via a block-scoped
//! `{ s8 *s = *(s8 **)arg0; ... *(s + off); }` both avoids burning an extra expression temp
//! during CSE forwarding and preserves the 4-byte stack slot for later stack locals (hypothesis,
//! compiler source unavailable).
use std::collections::HashSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_global_ptr_hoist_scoped_reload",
    families: &["ido_global_ptr_hoist_scoped_reload"],
    needs: &["source", "name"],
    order: 86,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_global_ptr_hoist_scoped_reload";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn has_control_or_call(clean: &[char], start: usize, end: usize) -> bool {
    if start >= end {
        return false;
    }
    let slice = &clean[start..end];
    if slice.contains(&'{') || slice.contains(&'}') {
        return true;
    }
    let ctrl_re = re(r"\b(?:if|else|for|while|do|switch|case|return|goto|break|continue)\b");
    if !finditer(&ctrl_re, clean, start, end).is_empty() {
        return true;
    }
    // Check for function calls `ident(` (excluding C casts like `(s32 *)`).
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    for m in finditer(&call_re, clean, start, end) {
        let callee = to_string(group(clean, &m, 1));
        if callee != "sizeof" {
            return true;
        }
    }
    false
}

fn pick_fresh_name(body: &[char]) -> &'static str {
    for cand in ["_hr_p", "_hr_p2", "_hr_p3", "_hr_p4"] {
        let pat = re(&format!(r"\b{cand}\b"));
        if finditer(&pat, body, 0, body.len()).is_empty() {
            return cand;
        }
    }
    "_hr_ptr"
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

fn rewrite_use_stmt(stmt: &str, var: &str, fresh: &str, reload_is_s8: bool) -> String {
    if reload_is_s8 {
        // Simplify `(s8 *)var` or `(s8 *) var` directly to `fresh` since `fresh` is already `s8 *`.
        let chars: Vec<char> = stmt.chars().collect();
        let cast_re = re(&format!(r"\(\s*s8\s*\*\s*\)\s*\b{var}\b"));
        let matches = finditer(&cast_re, &chars, 0, chars.len());
        if !matches.is_empty() {
            let edits: Vec<(usize, usize, Vec<char>)> = matches
                .into_iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap(), cs(fresh)))
                .collect();
            let after_cast = to_string(&edit(&chars, &edits));
            return replace_whole_ident(&after_cast, var, fresh);
        }
    }
    replace_whole_ident(stmt, var, fresh)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = &clean[part.opening..part.end];
    let fresh = pick_fresh_name(body);
    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Match function-scope pointer declarations: `    void *t6;\n` (or `s8 *`, `u8 *`, `Struct *`).
    let decl_re = re_m(&format!(
        r"^([ \t]*)(?:register\s+)?({IDENT})\s*\*\s*({IDENT})\s*;\s*\r?\n"
    ));
    let void_ptr_lval_re = re(r"^\*\s*\(\s*void\s*\*\*\s*\)\s*(.+)$");
    let typed_ptr_lval_re = re(&format!(r"^\*\s*\(\s*({IDENT})\s*\*\*\s*\)\s*(.+)$"));

    for dm in finditer(&decl_re, clean, part.opening, part.end) {
        let decl_start = dm[0].unwrap();
        let decl_end = dm[1].unwrap();
        let ptr_base_ty = to_string(group(clean, &dm, 2));
        let var = to_string(group(clean, &dm, 3));

        // Find all occurrences of `var` after its declaration.
        let occ_re = re(&format!(r"\b{var}\b"));
        let occs = finditer(&occ_re, clean, decl_end, part.end);
        // Expect exactly 3 occurrences: init (`var = rhs;`), store (`dst = var;`), deref use.
        if occs.len() != 3 {
            continue;
        }

        // 1. Init statement: `    var = <rhs>;\n`
        let init_re = re_m(&format!(
            r"^([ \t]*)\b{var}\s*=\s*([^;\n]+);\s*\r?\n"
        ));
        let Some(init_m) = finditer(&init_re, clean, decl_end, part.end).into_iter().next() else {
            continue;
        };
        let init_start = init_m[0].unwrap();
        let init_end = init_m[1].unwrap();
        let init_indent = to_string(group(clean, &init_m, 1));
        let rhs = to_string(group(clean, &init_m, 2)).trim().to_string();
        if occs[0][0].unwrap() < init_start || occs[0][1].unwrap() > init_end {
            continue;
        }
        // Only apply when there is no control flow or call between decl and init.
        if has_control_or_call(clean, decl_end, init_start) {
            continue;
        }

        // 2. Store statement: `    <dst> = var;\n`
        let store_re = re_m(&format!(
            r"^([ \t]*)([^=\n;]+?)\s*=\s*\b{var}\b\s*;\s*\r?\n"
        ));
        let Some(store_m) = finditer(&store_re, clean, init_end, part.end).into_iter().next() else {
            continue;
        };
        let store_start = store_m[0].unwrap();
        let store_end = store_m[1].unwrap();
        let dst = to_string(group(clean, &store_m, 2)).trim().to_string();
        if occs[1][0].unwrap() < store_start || occs[1][1].unwrap() > store_end {
            continue;
        }
        // Require at least one intervening statement between init and store (otherwise hoisting is a no-op).
        let between = to_string(&clean[init_end..store_start]);
        if between.trim().is_empty() {
            continue;
        }
        if has_control_or_call(clean, init_end, store_start) {
            continue;
        }
        // Reject if intervening statements mention the exact destination lvalue.
        if between.contains(&dst) {
            continue;
        }

        // 3. Use statement containing the 3rd occurrence of `var`.
        let use_pos = occs[2][0].unwrap();
        if use_pos < store_end {
            continue;
        }
        // Find the line bounds of the use statement.
        let mut line_start = use_pos;
        while line_start > part.opening && clean[line_start - 1] != '\n' {
            line_start -= 1;
        }
        let mut line_end = use_pos;
        while line_end < part.end && clean[line_end] != '\n' {
            line_end += 1;
        }
        let use_line = to_string(&clean[line_start..line_end]);
        let trimmed_use = use_line.trim();
        if !trimmed_use.ends_with(';') {
            continue;
        }
        if has_control_or_call(clean, store_end, line_start) {
            continue;
        }
        let between_store_use = to_string(&clean[store_end..line_start]);
        if between_store_use.contains(&dst) {
            continue;
        }
        // Must dereference `var` (pointer offset or arrow) rather than just copying it.
        if !trimmed_use.contains('*') && !trimmed_use.contains("->") && !trimmed_use.contains('[') {
            continue;
        }

        let use_indent_len = use_line.len() - use_line.trim_start().len();
        let use_indent = &use_line[..use_indent_len];

        // Choose the scoped reload declaration type and expression.
        let dst_chars: Vec<char> = dst.chars().collect();
        let (reload_decl, reload_is_s8) =
            if let Some(m) = finditer(&void_ptr_lval_re, &dst_chars, 0, dst_chars.len()).into_iter().next() {
                let base_expr = to_string(group(&dst_chars, &m, 1));
                (format!("s8 *{fresh} = *(s8 **){base_expr};"), true)
            } else if let Some(m) = finditer(&typed_ptr_lval_re, &dst_chars, 0, dst_chars.len()).into_iter().next() {
                let ty = to_string(group(&dst_chars, &m, 1));
                let base_expr = to_string(group(&dst_chars, &m, 2));
                let is_s8 = ty == "s8";
                (format!("{ty} *{fresh} = *({ty} **){base_expr};"), is_s8)
            } else {
                let is_s8 = ptr_base_ty == "s8";
                (format!("{ptr_base_ty} *{fresh} = {dst};"), is_s8)
            };

        let rewritten_use = rewrite_use_stmt(trimmed_use, &var, fresh, reload_is_s8);
        let scoped_use = format!("{use_indent}{{ {reload_decl} {rewritten_use} }}");
        let hoisted_store = format!("{init_indent}{dst} = {rhs};\n");

        let edits = vec![
            (decl_start, decl_end, vec![]),
            (init_start, init_end, cs(&hoisted_store)),
            (store_start, store_end, vec![]),
            (line_start, line_end, cs(&scoped_use)),
        ];
        push(edit(source, &edits));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_global_ptr_hoist_scoped_reload.variants" => {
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
    fn hoists_global_ptr_store_and_reloads_in_scoped_block() {
        let src = cs(
            "extern s32 D_8032AA74;\n\
             void func(s8 *arg0, s32 arg3, s32 arg4) {\n\
                 void *t6;\n\
                 t6 = (void *)D_8032AA74;\n\
                 *(s32 *)(arg0 + 4) = arg3;\n\
                 *(s16 *)(arg0 + 8) = 1;\n\
                 *(u8 *)(arg0 + 0x130) = 0;\n\
                 *(void **)arg0 = t6;\n\
                 *(f32 *)(arg0 + 0xC) = 0.0f;\n\
                 *(s32 *)(arg0 + 0x10) = arg4;\n\
                 *(s32 *)(arg0 + 0x58) = *(s32 *)((s8 *)t6 + 0x7168);\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(!out.contains("void *t6;"));
        assert!(out.contains("*(void **)arg0 = (void *)D_8032AA74;"));
        assert!(!out.contains("*(void **)arg0 = t6;"));
        assert!(out.contains(
            "{ s8 *_hr_p = *(s8 **)arg0; *(s32 *)(arg0 + 0x58) = *(s32 *)(_hr_p + 0x7168); }"
        ));
    }

    #[test]
    fn skips_when_local_has_extra_uses() {
        let src = cs(
            "extern s32 D_8032AA74;\n\
             void func(s8 *arg0, s32 arg3) {\n\
                 void *t6;\n\
                 t6 = (void *)D_8032AA74;\n\
                 *(s32 *)(arg0 + 4) = arg3;\n\
                 *(void **)arg0 = t6;\n\
                 *(s32 *)(arg0 + 0x58) = *(s32 *)((s8 *)t6 + 0x7168);\n\
                 *(s32 *)(arg0 + 0x5C) = *(s32 *)((s8 *)t6 + 0x716C);\n\
             }\n",
        );
        let res = variants(&src, &cs("func"));
        assert!(res.is_empty());
    }
}
