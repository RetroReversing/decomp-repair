//! Rust-only repair: fix missing callee return types, double-fnptr casts, and `u16` arg narrowing.
//!
//! 1. `callee_unset_float_return`: `void callee(...);` + `f32 unset_f0;` -> `f32 callee(...);` + `unset_f0 = callee(...);`
//! 2. `callee_double_fnptr_deref`: `T (**fn)(...); ((T (*)())fn)(args)` -> `(*fn)(args)`
//! 3. `callee_u16_param_narrow`: when target asm masks `$a0`..`$a3` with `andi $aN, $aN, 0xffff`
//!    and parameter `N` is `s32`/`int`, narrow parameter `N` to `u16`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "callee_prototype_evidence",
    families: &[
        "callee_unset_float_return",
        "callee_double_fnptr_deref",
        "callee_u16_param_narrow",
        "void_callee_return_capture",
    ],
    needs: &["source", "name", "asm"],
    order: 85,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAM_FLOAT_RET: &str = "callee_unset_float_return";
const FAM_FNPTR: &str = "callee_double_fnptr_deref";
const FAM_U16_PARAM: &str = "callee_u16_param_narrow";
const FAM_VOID_RET: &str = "void_callee_return_capture";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let asm_str = to_string(asm);
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |fam: &str, cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(fam), cand));
        }
    };

    // 1. `f32 unset_f0;` + `void callee(...);` + standalone call `callee(...);`
    let unset_f_re = re(&format!(r"\b(f32|f64)\s+(unset_f\d+)\s*;"));
    if let Some(um) = finditer(&unset_f_re, clean, part.opening, part.end).into_iter().next() {
        let fty = to_string(group(clean, &um, 1));
        let uvar = to_string(group(clean, &um, 2));
        let void_proto_re = re(&format!(r"\b(void)\s+({IDENT})\s*\([^;\n]*\)\s*;"));
        for pm in finditer(&void_proto_re, clean, 0, part.opening) {
            let callee = to_string(group(clean, &pm, 2));
            let call_re = re(&format!(r"([ \t]*)\b{callee}\s*\(([^;\n]*)\)\s*;"));
            let calls: Vec<_> = finditer(&call_re, clean, part.opening, part.end);
            if calls.len() == 1 {
                let cm = &calls[0];
                let indent = to_string(group(clean, cm, 1));
                let cargs = to_string(group(clean, cm, 2));
                let edits = vec![
                    (pm[2].unwrap(), pm[3].unwrap(), cs(&fty)),
                    (cm[0].unwrap(), cm[1].unwrap(), cs(&format!("{indent}{uvar} = {callee}({cargs});"))),
                ];
                push(FAM_FLOAT_RET, edit(source, &edits));
            }
        }
    }

    // 2. `T (**fn)(...);` called via `((T (*)())fn)(...)` -> `(*fn)(...)`
    let dbl_fn_re = re(&format!(r"\(\s*\*\*\s*({IDENT})\s*\)"));
    for dm in finditer(&dbl_fn_re, clean, part.opening, part.end) {
        let var = to_string(group(clean, &dm, 1));
        let cast_call_re = re(&format!(r"\(\s*\([^()\n]*\(\*\)\([^()\n]*\)\)\s*{var}\s*\)\s*\("));
        for cm in finditer(&cast_call_re, clean, part.opening, part.end) {
            push(FAM_FNPTR, edit(source, &[(cm[0].unwrap(), cm[1].unwrap(), cs(&format!("(*{var})(")))]));
        }
    }

    // 3. `andi $aN, $aN, 0xffff` in target asm -> narrow parameter N from `s32`/`int` to `u16`.
    let sig_start = source[..part.opening].iter().rposition(|&c| c == '\n').map(|i| i + 1).unwrap_or(0);
    let sig_str = to_string(&clean[sig_start..part.opening]);
    if let (Some(lp), Some(rp)) = (sig_str.find('('), sig_str.rfind(')')) {
        let params_str = &sig_str[lp + 1..rp];
        let mut param_spans: Vec<(usize, usize, String)> = vec![];
        let mut start = 0;
        let mut depth = 0i32;
        for (idx, ch) in params_str.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => depth -= 1,
                ',' if depth == 0 => {
                    param_spans.push((sig_start + lp + 1 + start, sig_start + lp + 1 + idx, params_str[start..idx].to_string()));
                    start = idx + 1;
                }
                _ => {}
            }
        }
        if !params_str[start..].trim().is_empty() {
            param_spans.push((sig_start + lp + 1 + start, sig_start + lp + 1 + params_str.len(), params_str[start..].to_string()));
        }
        for (pidx, (ps, pe, ptxt)) in param_spans.iter().enumerate() {
            if pidx >= 4 {
                break;
            }
            let reg_pat = format!("andi $a{pidx}, $a{pidx}, 0xffff");
            if !asm_str.is_empty() && !asm_str.contains(&reg_pat) {
                continue;
            }
            if asm_str.is_empty() {
                continue;
            }
            let trimmed = ptxt.trim();
            if let Some(rest) = trimmed.strip_prefix("s32 ").or_else(|| trimmed.strip_prefix("int ")) {
                let lead_ws: String = ptxt.chars().take_while(|c| c.is_whitespace()).collect();
                push(FAM_U16_PARAM, edit(source, &[(*ps, *pe, cs(&format!("{lead_ws}u16 {rest}")))]));
            }
        }
    }

    // 4. `void callee(...);` followed by `dst = arg;` when target asm stores `$v0` (`sw $v0` / `move $v1, $v0`).
    if asm_str.is_empty() || asm_str.contains("sw $v0,") || asm_str.contains("move $v1, $v0") {
        let void_proto_re = re(&format!(r"\b(void)\s+({IDENT})\s*\([^;\n]*\)\s*;"));
        for pm in finditer(&void_proto_re, clean, 0, part.opening) {
            let callee = to_string(group(clean, &pm, 2));
            let call_next_re = re(&format!(
                r"([ \t]*)\b{callee}\s*\(([^;\n]*)\)\s*;\s*\n([ \t]*)({IDENT})\s*=\s*({IDENT})\s*;"
            ));
            for cm in finditer(&call_next_re, clean, part.opening, part.end) {
                let indent = to_string(group(clean, &cm, 1));
                let cargs = to_string(group(clean, &cm, 2));
                let dst = to_string(group(clean, &cm, 4));
                let edits = vec![
                    (pm[2].unwrap(), pm[3].unwrap(), cs("s32")),
                    (cm[0].unwrap(), cm[1].unwrap(), cs(&format!("{indent}{dst} = {callee}({cargs});"))),
                ];
                push(FAM_VOID_RET, edit(source, &edits));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "callee_prototype_evidence.variants" => {
            let asm = if a.len() > 2 { text(a[2]) } else { vec![] };
            let v = variants(&text(a[0]), &text(a[1]), &asm);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn captures_unset_f0_from_void_callee() {
        let src = cs(
            "void vec3f_xy_dist(void *, void *);\n\
             void func(void) {\n\
                 f32 unset_f0;\n\
                 vec3f_xy_dist(a, b);\n\
                 if (unset_f0 > 0.0f) {}\n\
             }\n",
        );
        let res = variants(&src, &cs("func"), &cs(""));
        assert!(res.iter().any(|(f, t)| {
            let s = to_string(t);
            to_string(f) == FAM_FLOAT_RET && s.contains("f32 vec3f_xy_dist") && s.contains("unset_f0 = vec3f_xy_dist(a, b);")
        }));
    }

    #[test]
    fn derefs_double_function_pointer_call() {
        let src = cs(
            "void func(void) {\n\
                 M2C_UNK (**temp_v0_2)(s32);\n\
                 ((M2C_UNK (*)())temp_v0_2)(42);\n\
             }\n",
        );
        let res = variants(&src, &cs("func"), &cs(""));
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_FNPTR && to_string(t).contains("(*temp_v0_2)(42);")));
    }

    #[test]
    fn narrows_u16_param_from_asm_mask() {
        let src = cs("void func(s32 arg0, s32 arg1) {\n    bar(arg0, arg1);\n}\n");
        let asm = cs("andi $a1, $a1, 0xffff\njal bar\n");
        let res = variants(&src, &cs("func"), &asm);
        assert!(res.iter().any(|(f, t)| to_string(f) == FAM_U16_PARAM && to_string(t).contains("u16 arg1")));
    }
}
