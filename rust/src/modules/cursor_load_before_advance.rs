//! Rust-only repair: hoist cursor dereference `*temp` before advancing `*arg = temp + stride`.
//!
//! m2c emits:
//!     temp_v0 = *arg1;
//!     *arg1 = (s8 *) temp_v0 + 4;
//!     use(*temp_v0);
//! When the original C read `*(*arg1)++` (loading the word before storing the incremented cursor),
//! GCC schedules `lw $v1, ($v0)` before `sw $v0, ($a1)`. Materializing `val = *temp_v0;` before
//! `*arg1 = ...;` restores the original load/store order; dropping `const` on sibling pointer
//! parameters also prevents GCC from hoisting unrelated field loads across the cursor store.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "cursor_load_before_advance",
    families: &["cursor_load_before_advance"],
    needs: &["source", "name"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "cursor_load_before_advance";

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

    // Find `temp = *arg;` followed immediately by `*arg = ... temp ...;`
    let pair_re = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*\*({IDENT})\s*;\s*\n([ \t]*)\*\3\s*=\s*([^;\n]*\b\2\b[^;\n]*)\s*;"
    ));

    let body_text = to_string(&clean[part.opening..part.end]);
    // Collect local pointer types for `temp`.
    let decl_re = re(&format!(r"\b(s8|u8|s16|u16|s32|u32|f32|void|M2C_UNK)\s*\*\s*({IDENT})\s*;"));
    let mut local_types: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    for dm in finditer(&decl_re, clean, part.opening, part.end) {
        local_types.insert(to_string(group(clean, &dm, 2)), to_string(group(clean, &dm, 1)));
    }

    for m in finditer(&pair_re, clean, part.opening, part.end) {
        let indent = to_string(group(clean, &m, 1));
        let temp = to_string(group(clean, &m, 2));
        let arg = to_string(group(clean, &m, 3));
        let adv_rhs = to_string(group(clean, &m, 5));
        let pair_start = m[0].unwrap();
        let pair_end = m[1].unwrap();

        let elem_ty = local_types.get(&temp).map(|s| s.as_str()).unwrap_or("s32");
        if elem_ty == "void" {
            // Handle `void *temp = *arg; *arg = temp + 4;` with `M2C_FIELD(temp, s32 *, 0)` or `*(s32 *)temp`.
            let mf0_re = re(&format!(r"(?:M2C_FIELD\(\s*{temp}\s*,\s*s32\s*\*\s*,\s*0\s*\)|\*\s*\(\s*s32\s*\*\s*\)\s*{temp}\b)"));
            let after_uses: Vec<(usize, usize)> = finditer(&mf0_re, clean, pair_end, part.end)
                .into_iter()
                .map(|u| (u[0].unwrap(), u[1].unwrap()))
                .collect();
            if !after_uses.is_empty() {
                let val_name = "__cursor_val";
                let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
                    (part.opening + 1, part.opening + 1, cs(&format!("\n    s32 {val_name};"))),
                    (
                        pair_start,
                        pair_end,
                        cs(&format!(
                            "{indent}{temp} = *{arg};\n{indent}{val_name} = *(s32 *){temp};\n{indent}*{arg} = {adv_rhs};"
                        )),
                    ),
                ];
                for (us, ue) in &after_uses {
                    edits.push((*us, *ue, cs(val_name)));
                }
                push(edit(source, &edits));
            }
            continue;
        }
        // Check that `*temp` or `M2C_FIELD(temp, ..., 0)` is read after `pair_end`.
        let deref_re = re(&format!(r"\*\s*\b{}\b", temp));
        let after_uses: Vec<(usize, usize)> = finditer(&deref_re, clean, pair_end, part.end)
            .into_iter()
            .map(|u| (u[0].unwrap(), u[1].unwrap()))
            .collect();
        if after_uses.is_empty() {
            continue;
        }
        let val_name = "__cursor_val";
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        // Insert declaration right after `{`.
        edits.push((part.opening + 1, part.opening + 1, cs(&format!("\n    {elem_ty} {val_name};"))));
        // Rewrite `temp = *arg; *arg = adv_rhs;` -> `temp = *arg; val = *temp; *arg = adv_rhs;`
        let new_pair = format!("{indent}{temp} = *{arg};\n{indent}{val_name} = *{temp};\n{indent}*{arg} = {adv_rhs};");
        edits.push((pair_start, pair_end, cs(&new_pair)));
        for (us, ue) in &after_uses {
            edits.push((*us, *ue, cs(val_name)));
        }
        let cand = edit(source, &edits);
        push(cand.clone());

        // If the function has `const` on a sibling pointer param or M2C_FIELD cast, also propose
        // dropping `const` (prevents GCC from hoisting a sibling load before the `*arg` store).
        let sig_start = source[..part.opening].iter().rposition(|&c| c == '\n').map(|i| i + 1).unwrap_or(0);
        let fn_slice = to_string(&cand[sig_start..]);
        if fn_slice.contains("const ") {
            let mut stripped = to_string(&cand[..sig_start]);
            stripped.push_str(&fn_slice.replace("const ", ""));
            push(cs(&stripped));
        }
    }

    // Also handle the case where a `M2C_FIELD(arg0, ...)` read was hoisted into `key = ...` right before
    // `do { temp = *arg; *arg = ...; ... } while (0);` — inline `key` back after the advance.
    if body_text.contains("do {") && body_text.contains("while (0)") {
        let key_re = re(&format!(
            r"([ \t]*)({IDENT})\s*=\s*(M2C_FIELD\([^\n;]+\))\s*;\s*\n[ \t]*do\s*\{{\s*\n([ \t]*)({IDENT})\s*=\s*\*({IDENT})\s*;\s*\n[ \t]*\*\5\s*=\s*([^;\n]+);\s*\n"
        ));
        for m in finditer(&key_re, clean, part.opening, part.end) {
            let key = to_string(group(clean, &m, 2));
            let key_expr = to_string(group(clean, &m, 3));
            let indent = to_string(group(clean, &m, 4));
            let temp = to_string(group(clean, &m, 5));
            let arg = to_string(group(clean, &m, 6));
            let adv_rhs = to_string(group(clean, &m, 7));
            let elem_ty = local_types.get(&temp).map(|s| s.as_str()).unwrap_or("s32");
            if elem_ty == "void" {
                continue;
            }
            let ms = m[0].unwrap();
            let me = m[1].unwrap();
            let deref_re = re(&format!(r"\*\s*\b{}\b", temp));
            let after_uses: Vec<(usize, usize)> = finditer(&deref_re, clean, me, part.end)
                .into_iter()
                .map(|u| (u[0].unwrap(), u[1].unwrap()))
                .collect();
            if after_uses.is_empty() {
                continue;
            }
            let val_name = "__cursor_val";
            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
                (part.opening + 1, part.opening + 1, cs(&format!("\n    {elem_ty} {val_name};"))),
                (
                    ms,
                    me,
                    cs(&format!(
                        "{indent}do {{\n{indent}{temp} = *{arg};\n{indent}{val_name} = *{temp};\n{indent}*{arg} = {adv_rhs};\n{indent}{key} = {key_expr};\n"
                    )),
                ),
            ];
            for (us, ue) in &after_uses {
                edits.push((*us, *ue, cs(val_name)));
            }
            push(edit(source, &edits));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_load_before_advance.variants" => {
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
    fn hoists_deref_before_cursor_advance() {
        let src = cs("s32 func(void *arg0, s32 **arg1) {\n    s32 *temp_v0;\n    temp_v0 = *arg1;\n    *arg1 = (s8 *) temp_v0 + 4;\n    M2C_FIELD(arg0, u16 *, 0x1A) |= *temp_v0;\n    return 0;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(!res.is_empty());
        let first = to_string(&res[0].1);
        assert!(first.contains("__cursor_val = *temp_v0;"));
        assert!(first.contains("|=") && first.contains("__cursor_val"));
    }

    #[test]
    fn also_drops_const_on_sibling_param() {
        let src = cs("s32 func(const void *arg0, s32 **arg1) {\n    s32 *temp_v0;\n    temp_v0 = *arg1;\n    *arg1 = (s8 *) temp_v0 + 4;\n    if (M2C_FIELD(arg0, const s32 *, 0x20) != 0) {\n        *arg1 = (*temp_v0 * 4) + M2C_FIELD(arg0, const s32 *, 0x10);\n    }\n    return 0;\n}\n");
        let res = variants(&src, &cs("func"));
        assert!(res.iter().any(|(_, t)| !to_string(t).contains("const ")));
    }
}
