//! Rust-only repair: rewrite a stepped byte-pointer loop over an embedded subobject array
//! (`for (i = 0, entry = obj; i < N; i++, entry += STRIDE)` with `sub = entry + BASE;
//! callee(sub + K, ...); *(T *)(sub + M) = VAL;`) into a C++ `struct` with a `Sub subs[N]`
//! member at offset `BASE` and an `inline` member method on `Sub`.
//!
//! Under IDO 7.1 NCC (`ido-7.1-ncc -O2`, C++ `edgcpfe`), writing the subobject update via a
//! stepped `u8 *entry` pointer (or even a free `static inline` helper / cast pointer) lets
//! `edgcpfe`/`uopt` fold `BASE + M` into `entry` (`sb $s5, (BASE+M)($s0)`), dropping the
//! callee-saved subobject `this` register (`addiu $s3, $s0, BASE`) and shrinking the frame.
//! Expressing the array as `Sub subs[N]` inside `Obj` (with `Obj *obj` as parameter) and
//! calling `obj->subs[i].__sub_method(...)` preserves the `addiu $s3, $s0, BASE` subobject
//! `this` pointer across the call and restores exact register coloring and frame layout.
//!
//! Case: `aero-fighters-assaul` `func_8028B070` (`updateFallingParts`, `ido-7.1-ncc -O2`,
//! 85 insns): 531 -> 0 in one step.

use std::collections::{BTreeMap, HashSet};

use super::integer_repair_support::{view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "cpp_subobject_array_method";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn parse_int(s: &str) -> Option<usize> {
    let t = s.trim();
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        t.parse::<usize>().ok()
    }
}

fn type_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "unsigned" | "float" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

fn split_top_level_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' | '[' | '{' => {
                depth += 1;
                cur.push(ch);
            }
            ')' | ']' | '}' => {
                depth -= 1;
                cur.push(ch);
            }
            ',' if depth == 0 => {
                out.push(cur.trim().to_string());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur.trim().to_string());
    }
    out
}

fn extract_extern_prototypes(prefix: &str) -> (String, Vec<String>) {
    let mut other_lines = Vec::new();
    let mut protos = Vec::new();
    let proto_re = re(&format!(
        r"^(?:extern\s+)?(?:void|s8|u8|s16|u16|s32|u32|f32|f64|int|float|double|char)\s*\*?\s*{IDENT}\s*\([^;]*\)\s*;$"
    ));
    for line in prefix.lines() {
        let trimmed = line.trim();
        let chars = cs(trimmed);
        if !trimmed.is_empty() && !finditer(&proto_re, &chars, 0, chars.len()).is_empty() {
            let cleaned = trimmed.strip_prefix("extern ").unwrap_or(trimmed).trim();
            protos.push(cleaned.to_string());
        } else {
            other_lines.push(line);
        }
    }
    (other_lines.join("\n"), protos)
}

fn find_local_decl_type(body: &str, var: &str) -> Option<String> {
    let pat = re(&format!(
        r"(?m)^\s*([A-Za-z_]\w*(?:\s*\*)*)\s+\b{var}\b\s*(?:\[[^\]]+\])?\s*;"
    ));
    let chars = cs(body);
    let m = finditer(&pat, &chars, 0, chars.len()).into_iter().next()?;
    let raw_ty = to_string(group(&chars, &m, 1)).trim().to_string();
    let line = to_string(&chars[m[0].unwrap()..m[1].unwrap()]);
    if line.contains('[') {
        Some(format!("{raw_ty} *"))
    } else {
        Some(raw_ty)
    }
}

fn build_padded_struct(
    struct_name: &str,
    fields: &BTreeMap<usize, (String, String, usize)>,
    total_size: Option<usize>,
    method: Option<&str>,
) -> Option<String> {
    let mut out = format!("struct {struct_name} {{\n");
    let mut cursor = 0usize;
    let mut pad_idx = 0usize;
    for (&off, (ty, name, sz)) in fields {
        if off < cursor {
            return None;
        }
        if off > cursor {
            let gap = off - cursor;
            out.push_str(&format!("    u8 pad_{pad_idx}[0x{gap:X}];\n"));
            pad_idx += 1;
        }
        if ty.ends_with(']') {
            // Array type encoded as e.g. "u8[0x1]" or "__RepairSub[15]"
            let (elem_ty, dims) = ty.split_once('[')?;
            out.push_str(&format!("    {elem_ty} {name}[{dims};\n"));
        } else {
            out.push_str(&format!("    {ty} {name};\n"));
        }
        cursor = off + sz;
    }
    if let Some(tot) = total_size {
        if cursor > tot {
            return None;
        }
        if cursor < tot {
            let gap = tot - cursor;
            out.push_str(&format!("    u8 pad_{pad_idx}[0x{gap:X}];\n"));
        }
    }
    if let Some(m) = method {
        out.push('\n');
        out.push_str(m);
    }
    out.push_str("};\n");
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let src_str = to_string(source);
    if src_str.contains("extern \"C\"") || src_str.contains("__RepairSub") {
        return vec![];
    }

    let fn_name = to_string(name);
    let clean = &part.clean;

    // Find start of function signature by scanning backwards from `part.opening` to `;` or `}`.
    let mut sig_start = 0usize;
    for i in (0..part.opening).rev() {
        if clean[i] == ';' || clean[i] == '}' {
            sig_start = i + 1;
            break;
        }
    }
    while sig_start < part.opening && source[sig_start].is_whitespace() {
        sig_start += 1;
    }

    // Parse function signature: `<ret> <fn_name>(<first_param_ty> *<obj>, ...)`
    let sig_src = to_string(&source[sig_start..part.opening]);
    let sig_re = re(&format!(
        r"(?s)^(.*?\b{fn_name}\s*\()\s*(u8|s8|char|void)\s*\*\s*({IDENT})([^)]*)\)\s*$"
    ));
    let sig_chars = cs(&sig_src);
    let Some(sig_m) = finditer(&sig_re, &sig_chars, 0, sig_chars.len()).into_iter().next() else {
        return vec![];
    };
    let sig_before_params = to_string(group(&sig_chars, &sig_m, 1));
    let obj_var = to_string(group(&sig_chars, &sig_m, 3));
    let sig_rest_params = to_string(group(&sig_chars, &sig_m, 4));

    // Look for a strided `for (i = 0, entry = obj; i < N; i++, entry += STRIDE)` loop.
    let for_re = re(&format!(
        r"for\s*\(\s*({IDENT})\s*=\s*0\s*,\s*({IDENT})\s*=\s*{obj_var}\s*;\s*\1\s*(?:<|!=)\s*(0x[0-9A-Fa-f]+|\d+)\s*;\s*\1\+\+\s*,\s*\2\s*\+=\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"
    ));
    let Some(for_m) = finditer(&for_re, clean, part.opening, part.end).into_iter().next() else {
        return vec![];
    };
    let idx_var = to_string(group(clean, &for_m, 1));
    let entry_var = to_string(group(clean, &for_m, 2));
    let Some(count) = parse_int(&to_string(group(clean, &for_m, 3))) else {
        return vec![];
    };
    let Some(stride) = parse_int(&to_string(group(clean, &for_m, 4))) else {
        return vec![];
    };
    if count == 0 || stride < 8 {
        return vec![];
    }

    // Look for `sub = entry + BASE; callee(sub + CALL_OFF, EXTRA_ARG); *(STORE_TY *)(sub + STORE_OFF) = VAL;`
    let sub_seq_re = re(&format!(
        r"({IDENT})\s*=\s*{entry_var}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*;\s*({IDENT})\s*\(\s*\1\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*(?:,\s*([^)]+))?\)\s*;\s*\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*\1\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*=\s*([^;]+)\s*;"
    ));
    let Some(seq_m) = finditer(&sub_seq_re, clean, for_m[1].unwrap(), part.end)
        .into_iter()
        .next()
    else {
        return vec![];
    };

    let sub_var = to_string(group(clean, &seq_m, 1));
    let Some(base_off) = parse_int(&to_string(group(clean, &seq_m, 2))) else {
        return vec![];
    };
    if base_off == 0 {
        return vec![];
    }
    let callee = to_string(group(clean, &seq_m, 3));
    let Some(call_off) = parse_int(&to_string(group(clean, &seq_m, 4))) else {
        return vec![];
    };
    let extra_args_raw = if seq_m[10].is_some() && seq_m[11].is_some() {
        to_string(group(clean, &seq_m, 5)).trim().to_string()
    } else {
        String::new()
    };
    let store_ty = to_string(group(clean, &seq_m, 6));
    let Some(store_sz) = type_size(&store_ty) else {
        return vec![];
    };
    let Some(store_off) = parse_int(&to_string(group(clean, &seq_m, 7))) else {
        return vec![];
    };
    let store_val = to_string(group(clean, &seq_m, 8)).trim().to_string();

    if call_off >= stride || store_off + store_sz > stride {
        return vec![];
    }

    let body_raw = to_string(&source[part.opening..part.end]);

    // Build method parameter list from extra arguments (usually a local array/scalar like `mtx`).
    let extra_args = if extra_args_raw.is_empty() {
        vec![]
    } else {
        split_top_level_args(&extra_args_raw)
    };
    let mut method_params = Vec::new();
    let mut method_call_args = Vec::new();
    let mut invoke_args = Vec::new();
    for (idx, arg) in extra_args.iter().enumerate() {
        let Some(ty) = find_local_decl_type(&body_raw, arg) else {
            return vec![];
        };
        let pname = format!("a{idx}");
        method_params.push(format!("{ty} {pname}"));
        method_call_args.push(pname);
        invoke_args.push(arg.clone());
    }

    // Collect `*(TY *)(entry + OFF)` accesses inside the body where `base_off <= OFF < base_off + stride`.
    let mut sub_fields: BTreeMap<usize, (String, String, usize)> = BTreeMap::new();
    sub_fields.insert(call_off, ("u8[1]".to_string(), format!("f_{call_off:X}"), 1));
    sub_fields.insert(
        store_off,
        (store_ty.clone(), format!("f_{store_off:X}"), store_sz),
    );

    let entry_deref_re = re(&format!(
        r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*{entry_var}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"
    ));
    let body_chars = cs(&body_raw);
    let mut entry_derefs = Vec::new();
    for dm in finditer(&entry_deref_re, &body_chars, 0, body_chars.len()) {
        let ty = to_string(group(&body_chars, &dm, 1));
        let Some(sz) = type_size(&ty) else {
            return vec![];
        };
        let Some(off) = parse_int(&to_string(group(&body_chars, &dm, 2))) else {
            return vec![];
        };
        if off < base_off || off + sz > base_off + stride {
            return vec![];
        }
        let rel = off - base_off;
        let fname = format!("f_{rel:X}");
        if let Some((existing_ty, _, _)) = sub_fields.get(&rel) {
            if existing_ty != &ty {
                return vec![];
            }
        } else {
            sub_fields.insert(rel, (ty, fname.clone(), sz));
        }
        entry_derefs.push((
            to_string(&body_chars[dm[0].unwrap()..dm[1].unwrap()]),
            format!("{obj_var}->subs[{idx_var}].{fname}"),
        ));
    }

    // Collect `*(TY *)(obj + OFF)` accesses outside `[base_off, base_off + count * stride)`.
    let array_end = base_off + count * stride;
    let mut obj_fields: BTreeMap<usize, (String, String, usize)> = BTreeMap::new();
    obj_fields.insert(
        base_off,
        (
            format!("__RepairSub[{count}]"),
            "subs".to_string(),
            count * stride,
        ),
    );

    let obj_deref_re = re(&format!(
        r"\*\s*\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(\s*{obj_var}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"
    ));
    let mut obj_derefs = Vec::new();
    for om in finditer(&obj_deref_re, &body_chars, 0, body_chars.len()) {
        let ty = to_string(group(&body_chars, &om, 1));
        let Some(sz) = type_size(&ty) else {
            return vec![];
        };
        let Some(off) = parse_int(&to_string(group(&body_chars, &om, 2))) else {
            return vec![];
        };
        if off >= base_off && off < array_end {
            return vec![];
        }
        let fname = format!("f_{off:X}");
        if let Some((existing_ty, _, _)) = obj_fields.get(&off) {
            if existing_ty != &ty {
                return vec![];
            }
        } else {
            obj_fields.insert(off, (ty, fname.clone(), sz));
        }
        obj_derefs.push((
            to_string(&body_chars[om[0].unwrap()..om[1].unwrap()]),
            format!("{obj_var}->{fname}"),
        ));
    }

    // Build inline method on `__RepairSub`.
    let call_arg_list = if method_call_args.is_empty() {
        format!("f_{call_off:X}")
    } else {
        format!("f_{call_off:X}, {}", method_call_args.join(", "))
    };
    let method_str = format!(
        "    inline void __sub_method({}) {{\n        {callee}({call_arg_list});\n        f_{store_off:X} = {store_val};\n    }}\n",
        method_params.join(", ")
    );

    let Some(sub_struct) =
        build_padded_struct("__RepairSub", &sub_fields, Some(stride), Some(&method_str))
    else {
        return vec![];
    };
    let Some(obj_struct) = build_padded_struct("__RepairObj", &obj_fields, None, None) else {
        return vec![];
    };

    // Rewrite body.
    let mut new_body = body_raw.clone();
    // 1. Replace `for (i = 0, entry = obj; i < N; i++, entry += STRIDE)` -> `for (i = 0; i < N; i++)`.
    let for_exact = to_string(&source[for_m[0].unwrap()..for_m[1].unwrap()]);
    new_body = new_body.replace(&for_exact, &format!("for ({idx_var} = 0; {idx_var} < {count}; {idx_var}++)"));

    // 2. Replace `sub = entry + BASE; callee(...); *(T *)(sub + M) = VAL;` -> `obj->subs[i].__sub_method(...);`.
    let seq_exact = to_string(&source[seq_m[0].unwrap()..seq_m[1].unwrap()]);
    new_body = new_body.replace(
        &seq_exact,
        &format!("{obj_var}->subs[{idx_var}].__sub_method({});", invoke_args.join(", ")),
    );

    // 3. Replace `*(T *)(entry + OFF)` -> `obj->subs[i].f_REL`.
    for (old, new) in &entry_derefs {
        new_body = new_body.replace(old, new);
    }

    // 4. Replace `*(T *)(obj + OFF)` -> `obj->f_OFF`.
    for (old, new) in &obj_derefs {
        new_body = new_body.replace(old, new);
    }

    // 5. Cast remaining raw pointer arithmetic `obj + ` -> `(u8 *)obj + `.
    let obj_arith_re = re(&format!(r"\b{obj_var}\s*\+"));
    let nb_chars = cs(&new_body);
    let mut arith_edits = Vec::new();
    for am in finditer(&obj_arith_re, &nb_chars, 0, nb_chars.len()) {
        arith_edits.push((
            am[0].unwrap(),
            am[1].unwrap(),
            cs(&format!("(u8 *){obj_var} +")),
        ));
    }
    if !arith_edits.is_empty() {
        new_body = to_string(&super::integer_repair_support::edit(&nb_chars, &arith_edits));
    }

    // 6. Drop now-unused `entry_var` and `sub_var` declarations.
    let drop_decl_re = re(&format!(
        r"^\s*(?:u8|s8|char|void)\s*\*\s*(?:{entry_var}|{sub_var})\s*;\s*$"
    ));
    let mut body_lines = Vec::new();
    for line in new_body.lines() {
        let lc = cs(line);
        if !finditer(&drop_decl_re, &lc, 0, lc.len()).is_empty() {
            continue;
        }
        body_lines.push(line);
    }
    new_body = body_lines.join("\n");

    // Verify neither `entry_var` nor `sub_var` remains referenced.
    let leftover_re = re(&format!(r"\b(?:{entry_var}|{sub_var})\b"));
    let nb_check = cs(&new_body);
    if !finditer(&leftover_re, &nb_check, 0, nb_check.len()).is_empty() {
        return vec![];
    }

    // Assemble file with `extern "C"` wrapper for prototypes and function declaration.
    let prefix = to_string(&source[..sig_start]);
    let suffix = to_string(&source[part.end..]);
    let (prefix_rest, protos) = extract_extern_prototypes(&prefix);

    let new_sig = format!("{sig_before_params}__RepairObj *{obj_var}{sig_rest_params})");
    let mut rebuilt = String::new();
    if !prefix_rest.trim().is_empty() {
        rebuilt.push_str(prefix_rest.trim_end());
        rebuilt.push_str("\n\n");
    }
    if !protos.is_empty() {
        rebuilt.push_str("extern \"C\" {\n");
        for p in &protos {
            rebuilt.push_str(p);
            rebuilt.push('\n');
        }
        rebuilt.push_str("}\n\n");
    }
    rebuilt.push_str(&sub_struct);
    rebuilt.push('\n');
    rebuilt.push_str(&obj_struct);
    rebuilt.push('\n');
    rebuilt.push_str(&format!("extern \"C\" {};\n\n", new_sig.trim()));
    rebuilt.push_str(&new_sig);
    rebuilt.push(' ');
    rebuilt.push_str(&new_body);
    rebuilt.push_str(&suffix);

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
        "cpp_subobject_array_method.variants" => {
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
    fn rewrites_strided_subobject_loop_to_cpp_inline_method() {
        let src = r#"void copy_matrix(void *, void *);
void math_mtx4Identity(float *);

s32 func_8028B070(u8 *obj, s32 arg1, f32 dt) {
    f32 mtx[16];
    s32 i;
    u8 *entry;
    u8 *sub;
    u8 *vec;
    f32 fallTime;

    math_mtx4Identity(mtx);
    *(f32 *)(obj + 0x12FC) += dt;
    for (i = 0, entry = obj; i < 15; i++, entry += 0x11C) {
        if (*(s16 *)(entry + 0x158) < 0) {
            continue;
        }
        vec = obj + i * 0xC;
        *(f32 *)(vec + 0x1248) = *(f32 *)(vec + 0x1194) + *(f32 *)(vec + 0x1248);
        *(f32 *)(vec + 0x124C) = *(f32 *)(vec + 0x1198) + *(f32 *)(vec + 0x124C);
        *(f32 *)(vec + 0x1250) = *(f32 *)(vec + 0x119C) + *(f32 *)(vec + 0x1250);
        mtx[12] = *(f32 *)(vec + 0x1248);
        mtx[13] = *(f32 *)(vec + 0x124C);
        fallTime = *(f32 *)(obj + 0x12FC);
        mtx[14] = *(f32 *)(vec + 0x1250) - (2.0f * *(f32 *)(obj + 0x1300) * fallTime * fallTime);
        sub = entry + 0xF0;
        copy_matrix(sub + 4, mtx);
        *(s8 *)(sub + 0xAC) = 1;
    }
    if (*(s16 *)(obj + 0x68) == -1) {
        return 0;
    }
    return 1;
}
"#;
        let out = variants(&cs(src), &cs("func_8028B070"));
        assert_eq!(out.len(), 1);
        assert_eq!(to_string(&out[0].0), FAMILY);
        let text = to_string(&out[0].1);
        assert!(text.contains("extern \"C\" {"));
        assert!(text.contains("struct __RepairSub {"));
        assert!(text.contains("inline void __sub_method(f32 * a0) {"));
        assert!(text.contains("copy_matrix(f_4, a0);"));
        assert!(text.contains("f_AC = 1;"));
        assert!(text.contains("struct __RepairObj {"));
        assert!(text.contains("__RepairSub subs[15];"));
        assert!(text.contains("for (i = 0; i < 15; i++)"));
        assert!(text.contains("obj->subs[i].f_68 < 0"));
        assert!(text.contains("obj->subs[i].__sub_method(mtx);"));
        assert!(text.contains("vec = (u8 *)obj + i * 0xC;"));
        assert!(!text.contains("u8 *entry;"));
        assert!(!text.contains("u8 *sub;"));
    }

    #[test]
    fn skips_loop_without_subobject_offset() {
        let src = r#"void copy_matrix(void *, void *);
s32 updateSlotTrajectories(u8 *obj, s32 arg1, f32 dt) {
    f32 mtx[16];
    s32 i;
    u8 *entry;
    for (i = 0, entry = obj; i < 10; i++, entry += 0x1DC) {
        copy_matrix(entry + 4, mtx);
        *(s8 *)(entry + 0xAC) = 1;
    }
    return 1;
}
"#;
        let out = variants(&cs(src), &cs("updateSlotTrajectories"));
        assert!(out.is_empty());
    }
}
