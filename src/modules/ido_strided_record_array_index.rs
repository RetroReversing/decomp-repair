//! Rust-only repair: fold m2c strided element-pointer locals (`p = base + idx * STRIDE`)
//! and their spill copies back into typed struct-array indexing (`base[idx].f_OFF`) on the
//! base parameter, optionally repairing unreferenced local stack-array call arguments and
//! stripping `do { ... } while (0);` fences.
//!
//! Under IDO 7.1 `-O2`, keeping explicit pointer locals `p0 = &base[i0]; p1 = &base[i1]; p2 = &base[i2];`
//! or m2c's `temp_v1 / sp28 / temp_s0 / temp_s1` temps forces an extra callee-saved register (`$s2`)
//! and/or inflates the stack frame (`0x60`–`0x68` vs target `0x50`), whereas indexing `base[idx].f_OFF`
//! directly lets IDO's own CSE keep `base[i1]`/`base[i2]` in `$s0`/`$s1` and spill `base[i0]` to `$v1`.
//!
//! When m2c also mis-decompiled a 3-argument call taking two local stack arrays (`arr1`, `arr2`)
//! populated right before the call as `callee(float_temp, out)` (leaving `arr1`/`arr2` written but
//! never read), this module also proposes the combined child with `callee(out, arr1, arr2)` and
//! fences removed.
//!
//! Case: `aero-fighters-assaul` `func_80212C84` (IDO 7.1 `-O2`, 104 insns): saved best score 209 -> 0
//! in one step.

use super::aero_text::text;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, HashMap, HashSet};

const FAMILY: &str = "ido_strided_record_array_index";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 87,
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

fn canonical_type(ty: &str) -> &str {
    match ty.trim() {
        "short" => "s16",
        "int" => "s32",
        "unsigned" => "u32",
        "float" => "f32",
        "double" => "f64",
        other => other,
    }
}

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{ident}\b")), clean, from, to).len()
}

fn count_writes(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    let pat = re(&format!(
        r"(?<![\w.>*])\b{ident}\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)|(?:\+\+|--)\s*{ident}\b"
    ));
    finditer(&pat, clean, from, to).len()
}

/// Strip `do {` and `} while (0);` wrappers from a function body string while keeping inner statements.
fn strip_do_while_zero_fences(src: &str) -> String {
    let mut s = src.to_string();
    loop {
        let before = s.clone();
        // Remove matching `do { ... } while (0);` pairs from innermost out.
        if let Some(do_pos) = s.find("do {") {
            let open_brace = do_pos + 3;
            let bytes = s.as_bytes();
            let mut depth = 0i32;
            let mut close_brace = None;
            for (i, &b) in bytes.iter().enumerate().skip(open_brace) {
                if b == b'{' {
                    depth += 1;
                } else if b == b'}' {
                    depth -= 1;
                    if depth == 0 {
                        close_brace = Some(i);
                        break;
                    }
                }
            }
            if let Some(cb) = close_brace {
                let after = &s[cb + 1..];
                let trimmed = after.trim_start();
                let ws_len = after.len() - trimmed.len();
                if let Some(rest) = trimmed.strip_prefix("while") {
                    let rest_t = rest.trim_start();
                    if let Some(after_cond) = rest_t
                        .strip_prefix("(0);")
                        .or_else(|| rest_t.strip_prefix("( 0 );"))
                    {
                        let end_pos = cb + 1 + ws_len + (trimmed.len() - after_cond.len());
                        let inner = &s[open_brace + 1..cb];
                        s = format!("{}{}{}", &s[..do_pos], inner.trim(), &s[end_pos..]);
                    }
                }
            }
        }
        if s == before {
            break;
        }
    }
    s
}

/// Build a `typedef struct { ... } __repair_strided_rec;` of exact byte size `stride`.
fn build_record_typedef(fields: &BTreeMap<usize, String>, stride: usize) -> Option<String> {
    let mut out = String::from("typedef struct {\n");
    let mut cursor = 0usize;
    for (&off, ty) in fields {
        let sz = type_size(ty)?;
        if off < cursor || off + sz > stride {
            return None;
        }
        if off > cursor {
            out.push_str(&format!("    u8 pad_{cursor}[{}];\n", off - cursor));
        }
        out.push_str(&format!("    {ty} f_{off};\n"));
        cursor = off + sz;
    }
    if cursor < stride {
        out.push_str(&format!("    u8 pad_{cursor}[{}];\n", stride - cursor));
    }
    out.push_str("} __repair_strided_rec;\n");
    Some(out)
}

/// Parse `typedef struct { ... } NAME;` declarations before `limit` to map `(struct_name, field_name) -> (ty, offset)`.
fn parse_repair_record_typedefs(
    clean: &[char],
    limit: usize,
) -> HashMap<(String, String), (String, usize)> {
    let mut map = HashMap::new();
    let td_re = re(&format!(
        r"typedef\s+struct\s*\{{([^}}]*)\}}\s*({IDENT})\s*;"
    ));
    let fld_re = re(&format!(
        r"(s8|u8|s16|u16|s32|u32|f32|f64|short|int|unsigned|float|double|char)\s+({IDENT})\s*;"
    ));
    for m in finditer(&td_re, clean, 0, limit) {
        let body = group(clean, &m, 1);
        let tname = to_string(group(clean, &m, 2));
        let mut off = 0usize;
        for fm in finditer(&fld_re, body, 0, body.len()) {
            let ty = canonical_type(&to_string(group(body, &fm, 1))).to_string();
            let fname = to_string(group(body, &fm, 2));
            let Some(sz) = type_size(&ty) else {
                break;
            };
            // Align offset to field size (standard MIPS struct layout).
            let rem = off % sz;
            if rem != 0 {
                off += sz - rem;
            }
            // If field name is `field_<hex_or_dec>`, trust the struct offset.
            map.insert((tname.clone(), fname), (ty, off));
            off += sz;
        }
    }
    map
}

/// Find unreferenced local arrays written before a 2-arg call `callee(f_temp, out_arg)` where
/// `f_temp` is a float local and `out_arg` is a parameter/local, and rewrite to
/// `callee(out_arg, arr1, arr2)` + `void callee(s32, T *, T *);`.
fn fix_unreferenced_array_call(src: &str, func_name: &str) -> Option<String> {
    let chars = cs(src);
    let part = view(&chars, &cs(func_name))?;
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end;

    // 1. Find local array declarations: `f32 arr[N];` (in declaration order).
    let arr_re = re_m(&format!(
        r"^[ \t]*(f32|s32|u32|s16|u16)\s+({IDENT})\s*\[\s*(\d+)\s*\]\s*;[ \t]*\n"
    ));
    let mut arrays: Vec<(String, String)> = vec![]; // (type, name)
    for m in finditer(&arr_re, clean, body_start, body_end) {
        let ty = to_string(group(clean, &m, 1));
        let aname = to_string(group(clean, &m, 2));
        // Check that every mention in body (excluding its declaration) is an indexed write `aname[...] =`.
        let uses = finditer(&re(&format!(r"\b{aname}\b")), clean, m[1].unwrap(), body_end);
        let writes = finditer(
            &re(&format!(r"\b{aname}\s*\[[^\]]+\]\s*=")),
            clean,
            m[1].unwrap(),
            body_end,
        );
        if !uses.is_empty() && uses.len() == writes.len() {
            arrays.push((ty, aname));
        }
    }
    if arrays.len() != 2 || arrays[0].0 != arrays[1].0 {
        return None;
    }
    let arr_ty = &arrays[0].0;
    let arr1 = &arrays[0].1;
    let arr2 = &arrays[1].1;

    // 2. Find float locals in the function.
    let flt_re = re_m(&format!(r"^[ \t]*f32\s+({IDENT})\s*;[ \t]*\n"));
    let mut float_locals: HashSet<String> = HashSet::new();
    for m in finditer(&flt_re, clean, body_start, body_end) {
        float_locals.insert(to_string(group(clean, &m, 1)));
    }
    if float_locals.is_empty() {
        return None;
    }

    // 3. Find a 2-arg call `callee(a0, a1);` after the last write to `arr1`/`arr2` where `a0` is a float local.
    let call_re = re(&format!(
        r"\b({IDENT})\s*\(\s*({IDENT})\s*,\s*({IDENT})\s*\)\s*;"
    ));
    let mut target_call = None;
    for m in finditer(&call_re, clean, body_start, body_end) {
        let callee = to_string(group(clean, &m, 1));
        let a0 = to_string(group(clean, &m, 2));
        let a1 = to_string(group(clean, &m, 3));
        if float_locals.contains(&a0) && !float_locals.contains(&a1) {
            target_call = Some((m[0].unwrap(), m[1].unwrap(), callee, a1));
            break;
        }
    }
    let (c_start, c_end, callee, out_arg) = target_call?;

    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(
        c_start,
        c_end,
        cs(&format!("{callee}({out_arg}, {arr1}, {arr2});")),
    )];

    // 4. Update prototype of `callee` before function if it declares 2 parameters `(f32, ...)`.
    let proto_re = re(&format!(
        r"\b(?:s32|u32|void|f32)\s+{callee}\s*\(\s*f32\s*,\s*(?:s32|u32|void\s*\*)\s*\)\s*;"
    ));
    for pm in finditer(&proto_re, clean, 0, part.opening) {
        edits.push((
            pm[0].unwrap(),
            pm[1].unwrap(),
            cs(&format!("void {callee}(s32, {arr_ty} *, {arr_ty} *);")),
        ));
    }

    edits.sort_by_key(|e| e.0);
    if edits.windows(2).any(|w| w[0].1 > w[1].0) {
        return None;
    }
    Some(to_string(&edit(&chars, &edits)))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end;

    // 1. Parse function header parameters to find candidate `s32` / `void *` base parameters.
    let sig_end = {
        let mut p = part.opening;
        while p > 0 && clean[p] != ')' {
            p -= 1;
        }
        p
    };
    let sig_start = {
        let mut depth = 0i32;
        let mut p = sig_end;
        let mut found = 0usize;
        loop {
            if clean[p] == ')' {
                depth += 1;
            } else if clean[p] == '(' {
                depth -= 1;
                if depth == 0 {
                    found = p;
                    break;
                }
            }
            if p == 0 {
                break;
            }
            p -= 1;
        }
        found
    };
    if sig_start >= sig_end || clean[sig_start] != '(' {
        return vec![];
    }
    // Find the start of the function signature line (for inserting typedefs before it).
    let func_start = {
        let mut p = sig_start;
        while p > 0 && clean[p - 1] != '\n' {
            p -= 1;
        }
        p
    };

    let param_re = re(&format!(r"\b(s32|u32|void\s*\*)\s*({IDENT})\b"));
    let mut params: Vec<(usize, usize, String)> = vec![];
    for pm in finditer(&param_re, clean, sig_start + 1, sig_end) {
        params.push((pm[0].unwrap(), pm[1].unwrap(), to_string(group(clean, &pm, 2))));
    }
    if params.is_empty() {
        return vec![];
    }

    let repair_records = parse_repair_record_typedefs(clean, func_start);
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for (p_start, p_end, base_param) in &params {
        // 2. Check for `base_copy = base_param; base_param = 0;` scaffolding.
        let mut base_names = vec![base_param.clone()];
        let mut scaffold_edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let mut dead_locals: Vec<String> = vec![];

        let copy_re = re_m(&format!(
            r"^[ \t]*({IDENT})\s*=\s*{base_param}\s*;[ \t]*\n[ \t]*{base_param}\s*=\s*0\s*;[ \t]*\n"
        ));
        if let Some(cm) = finditer(&copy_re, clean, body_start, body_end).into_iter().next() {
            let alias = to_string(group(clean, &cm, 1));
            if alias != *base_param && count_writes(clean, body_start, body_end, &alias) == 1 {
                base_names.push(alias.clone());
                dead_locals.push(alias);
                scaffold_edits.push((cm[0].unwrap(), cm[1].unwrap(), vec![]));
            }
        }

        let base_alt = base_names.join("|");

        // 3. Find strided element pointers derived from `base_alt`:
        //    Form A: `ptr = (unsigned)base + (idx * S);` or `ptr = base + ((u32)idx * S);` or `ptr = base + (idx * S);`
        let form_a = re_m(&format!(
            r"^[ \t]*({IDENT})\s*=\s*(?:\(\s*(?:unsigned|u32|s32|void\s*\*|char\s*\*)\s*\)\s*)?(?:{base_alt})\s*\+\s*\(\s*(?:\(\s*(?:u32|s32|unsigned)\s*\)\s*)?({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|\d+)\s*\)\s*;[ \t]*\n"
        ));
        //    Form B: `ptr = (void *)(base); ptr = (void *)((char *)ptr + (s32)((idx * S)));`
        let form_b = re_m(&format!(
            r"^[ \t]*({IDENT})\s*=\s*\(\s*void\s*\*\s*\)\s*\(\s*(?:{base_alt})\s*\)\s*;\s*\1\s*=\s*\(\s*void\s*\*\s*\)\s*\(\s*\(\s*char\s*\*\s*\)\s*\1\s*\+\s*\(\s*s32\s*\)\s*\(\s*\(\s*({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|\d+)\s*\)\s*\)\s*\)\s*;[ \t]*\n"
        ));

        let mut stride_groups: BTreeMap<usize, Vec<(String, String, usize, usize)>> = BTreeMap::new();
        for m in finditer(&form_a, clean, body_start, body_end) {
            let ptr = to_string(group(clean, &m, 1));
            let idx = to_string(group(clean, &m, 2));
            let Some(stride) = parse_int(&to_string(group(clean, &m, 3))) else {
                continue;
            };
            if stride < 4 || stride % 4 != 0 || ptr == idx {
                continue;
            }
            if count_writes(clean, body_start, body_end, &ptr) != 1
                || count_writes(clean, body_start, body_end, &idx) != 0
            {
                continue;
            }
            stride_groups
                .entry(stride)
                .or_default()
                .push((ptr, idx, m[0].unwrap(), m[1].unwrap()));
        }
        for m in finditer(&form_b, clean, body_start, body_end) {
            let ptr = to_string(group(clean, &m, 1));
            let idx = to_string(group(clean, &m, 2));
            let Some(stride) = parse_int(&to_string(group(clean, &m, 3))) else {
                continue;
            };
            if stride < 4 || stride % 4 != 0 || ptr == idx {
                continue;
            }
            if count_writes(clean, body_start, body_end, &ptr) != 2
                || count_writes(clean, body_start, body_end, &idx) != 0
            {
                continue;
            }
            stride_groups
                .entry(stride)
                .or_default()
                .push((ptr, idx, m[0].unwrap(), m[1].unwrap()));
        }

        for (stride, ptrs) in stride_groups {
            if ptrs.len() < 2 {
                continue;
            }

            let mut edits = scaffold_edits.clone();
            let mut local_dead = dead_locals.clone();
            let mut ptr_to_idx: HashMap<String, String> = HashMap::new();
            let mut used_repair_typedefs: HashSet<String> = HashSet::new();

            for (ptr, idx, s0, s1) in &ptrs {
                edits.push((*s0, *s1, vec![]));
                local_dead.push(ptr.clone());
                ptr_to_idx.insert(ptr.clone(), idx.clone());

                // 3b. Single-assignment spill copies of `ptr`: `sp28 = ptr;`
                let spill_re = re_m(&format!(r"^[ \t]*({IDENT})\s*=\s*{ptr}\s*;[ \t]*\n"));
                for sm in finditer(&spill_re, clean, *s1, body_end) {
                    let alias = to_string(group(clean, &sm, 1));
                    if alias == *ptr || ptr_to_idx.contains_key(&alias) {
                        continue;
                    }
                    if count_writes(clean, body_start, body_end, &alias) == 1 {
                        edits.push((sm[0].unwrap(), sm[1].unwrap(), vec![]));
                        local_dead.push(alias.clone());
                        ptr_to_idx.insert(alias, idx.clone());
                    }
                }
            }

            // 4. Find all field accesses through `ptr_to_idx` keys and infer struct layout.
            let ptr_keys: Vec<String> = ptr_to_idx.keys().cloned().collect();
            let ptr_alt = ptr_keys.join("|");

            let mut fields: BTreeMap<usize, String> = BTreeMap::new();
            let mut layout_ok = true;

            // Access Form 1: `(*(T *)((char *)(ptr) + OFF))` or `(*(T *)((s8 *)(ptr) + OFF))`
            let acc_cast_re = re(&format!(
                r"\(\s*\*\s*\(\s*(s8|u8|s16|u16|s32|u32|f32|f64)\s*\*\s*\)\s*\(\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*\(?\s*({ptr_alt})\s*\)?\s*\+\s*(0x[0-9a-fA-F]+|\d+)\s*\)\s*\)"
            ));
            for am in finditer(&acc_cast_re, clean, body_start, body_end) {
                let ty = canonical_type(&to_string(group(clean, &am, 1))).to_string();
                let p = to_string(group(clean, &am, 2));
                let Some(off) = parse_int(&to_string(group(clean, &am, 3))) else {
                    layout_ok = false;
                    break;
                };
                if let Some(prev) = fields.get(&off) {
                    if prev != &ty {
                        layout_ok = false;
                        break;
                    }
                } else {
                    fields.insert(off, ty);
                }
                let idx = &ptr_to_idx[&p];
                edits.push((
                    am[0].unwrap(),
                    am[1].unwrap(),
                    cs(&format!("{base_param}[{idx}].f_{off}")),
                ));
            }
            if !layout_ok {
                continue;
            }

            // Access Form 2: `(((__repair_record_...*)ptr)->field_X)` or `((__repair_record_...*)ptr)->field_X`
            let acc_rec_re = re(&format!(
                r"\(\s*\(\s*\(\s*({IDENT})\s*\*\s*\)\s*({ptr_alt})\s*\)\s*->\s*({IDENT})\s*\)"
            ));
            for am in finditer(&acc_rec_re, clean, body_start, body_end) {
                let tname = to_string(group(clean, &am, 1));
                let p = to_string(group(clean, &am, 2));
                let fname = to_string(group(clean, &am, 3));
                let Some((ty, off)) = repair_records.get(&(tname.clone(), fname)) else {
                    layout_ok = false;
                    break;
                };
                if let Some(prev) = fields.get(off) {
                    if prev != ty {
                        layout_ok = false;
                        break;
                    }
                } else {
                    fields.insert(*off, ty.clone());
                }
                used_repair_typedefs.insert(tname);
                let idx = &ptr_to_idx[&p];
                edits.push((
                    am[0].unwrap(),
                    am[1].unwrap(),
                    cs(&format!("{base_param}[{idx}].f_{off}")),
                ));
            }
            if !layout_ok || fields.is_empty() {
                continue;
            }

            let Some(rec_typedef) = build_record_typedef(&fields, stride) else {
                continue;
            };

            // 5. Retype base parameter and insert typedef right before the function.
            edits.push((
                *p_start,
                *p_end,
                cs(&format!("__repair_strided_rec *{base_param}")),
            ));
            edits.push((func_start, func_start, cs(&rec_typedef)));

            // Remove replaced `__repair_record_*` typedefs if unused elsewhere.
            for tname in &used_repair_typedefs {
                let td_re = re_m(&format!(
                    r"^[ \t]*typedef\s+struct\s*\{{[^}}]*\}}\s*{tname}\s*;[ \t]*\n?"
                ));
                for tm in finditer(&td_re, clean, 0, func_start) {
                    edits.push((tm[0].unwrap(), tm[1].unwrap(), vec![]));
                }
            }

            edits.sort_by_key(|e| (e.0, e.1));
            if edits.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let prelim = edit(source, &edits);

            // 6. Verify every removed pointer/alias local has no remaining uses in the body,
            //    and delete their declarations.
            let Some(pview) = view(&prelim, name) else {
                continue;
            };
            let pclean = &pview.clean;
            let pbody_start = pview.opening + 1;
            let pbody_end = pview.end;
            let mut decl_edits: Vec<(usize, usize, Vec<char>)> = vec![];
            let mut all_dead = true;
            let mut seen_dead: HashSet<String> = HashSet::new();
            for lname in &local_dead {
                if !seen_dead.insert(lname.clone()) {
                    continue;
                }
                let decl_re = re_m(&format!(
                    r"^[ \t]*(?:register\s+)?(?:void|s32|u32|char|s8|u8|s16|u16)\s*\*?\s*{lname}\s*;[ \t]*\n"
                ));
                let decls = finditer(&decl_re, pclean, pbody_start, pbody_end);
                let total_mentions = count_ident(pclean, pbody_start, pbody_end, lname);
                if total_mentions != decls.len() {
                    all_dead = false;
                    break;
                }
                for dm in decls {
                    decl_edits.push((dm[0].unwrap(), dm[1].unwrap(), vec![]));
                }
            }
            if !all_dead {
                continue;
            }
            decl_edits.sort_by_key(|e| e.0);
            if decl_edits.windows(2).any(|w| w[0].1 > w[1].0) {
                continue;
            }
            let cand1 = if decl_edits.is_empty() {
                prelim
            } else {
                edit(&prelim, &decl_edits)
            };

            if cand1 != source && seen.insert(cand1.clone()) {
                out.push((cs(FAMILY), cand1.clone()));
            }

            // 7. Also emit combined child with `do { } while (0)` fences stripped and
            //    unreferenced local stack-array call arguments repaired (when applicable).
            let cand1_str = to_string(&cand1);
            let stripped = strip_do_while_zero_fences(&cand1_str);
            let func_name_str = to_string(name);
            if let Some(fixed_call) = fix_unreferenced_array_call(&stripped, &func_name_str) {
                let cand2 = cs(&fixed_call);
                if cand2 != source && seen.insert(cand2.clone()) {
                    out.push((cs(FAMILY), cand2));
                }
            } else if stripped != cand1_str {
                let cand2 = cs(&stripped);
                if cand2 != source && seen.insert(cand2.clone()) {
                    out.push((cs(FAMILY), cand2));
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_strided_record_array_index.variants" => {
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
    fn folds_strided_pointer_locals_and_fixes_unreferenced_array_call() {
        let src = cs(concat!(
            "s32 func_A();\n",
            "s32 func_B(f32,  s32);\n",
            "s32 func_C();\n",
            "typedef struct { short field_0; short field_2; short field_4; } __repair_record_temp_v1;\n",
            "s32 func_test(s32 arg0_in, s32 arg1, s32 arg2, s32 arg3, s32 arg4) {\n",
            "    f32 sp44[3];\n",
            "    f32 sp38[3];\n",
            "  s32 arg0;\n",
            "    void *sp28;\n",
            "    f32 temp_fa0;\n",
            "    f32 temp_fv0;\n",
            "    f32 temp_fv1;\n",
            "    void *temp_v1;\n",
            "    void *temp_s0;\n",
            "    void *temp_s1;\n",
            "\n",
            "    temp_v1 = (unsigned)arg0_in + (arg1 * 0x10);\n",
            "  arg0 = arg0_in;\n",
            "  arg0_in = 0;\n",
            "    temp_fv0 = (f32) (((__repair_record_temp_v1*)temp_v1)->field_0);\n",
            "    temp_s1 = arg0 + ((u32)arg3 * 0x10);\n",
            "    temp_fv1 = (f32) (((__repair_record_temp_v1*)temp_v1)->field_2);\n",
            "    temp_fa0 = (f32) (((__repair_record_temp_v1*)temp_v1)->field_4);\n",
            "    temp_s0 = (void *)(arg0); temp_s0 = (void *)((char *)temp_s0 + (s32)((arg2 * 0x10)));\n",
            "    sp44[0] = (f32) (*(s16 *)((char *)(temp_s0) + 0)) - temp_fv0;\n",
            "    sp44[1] = (f32) (*(s16 *)((char *)(temp_s0) + 2)) - temp_fv1;\n",
            "    sp44[2] = (f32) (*(s16 *)((char *)(temp_s0) + 4)) - temp_fa0;\n",
            "    sp38[0] = (f32) (*(s16 *)((char *)(temp_s1) + 0)) - temp_fv0;\n",
            "    sp38[1] = (f32) (*(s16 *)((char *)(temp_s1) + 2)) - temp_fv1;\n",
            "    sp28 = temp_v1;\n",
            "    sp38[2] = (f32) (*(s16 *)((char *)(temp_s1) + 4)) - temp_fa0;\n",
            "    do { func_B(temp_fa0,  arg4);\n",
            "    if (func_C(arg4, arg4) == 0) {\n",
            "        do { func_A((s32) (*(s16 *)((char *)(sp28) + 0)), (s32) (*(s16 *)((char *)(temp_s0) + 0))); } while (0);\n",
            "        func_A((s32) (*(s16 *)((char *)(temp_s1) + 0)));\n",
            "        return 0;\n",
            "    } } while (0);\n",
            "    return 1;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_test"));
        assert_eq!(res.len(), 2);
        let combined = to_string(&res[1].1);
        assert!(combined.contains("typedef struct {\n    s16 f_0;\n    s16 f_2;\n    s16 f_4;\n    u8 pad_6[10];\n} __repair_strided_rec;"));
        assert!(combined.contains("s32 func_test(__repair_strided_rec *arg0_in, s32 arg1, s32 arg2, s32 arg3, s32 arg4)"));
        assert!(combined.contains("void func_B(s32, f32 *, f32 *);"));
        assert!(combined.contains("func_B(arg4, sp44, sp38);"));
        assert!(combined.contains("arg0_in[arg1].f_0"));
        assert!(combined.contains("arg0_in[arg2].f_0"));
        assert!(combined.contains("arg0_in[arg3].f_0"));
        assert!(!combined.contains("temp_v1"));
        assert!(!combined.contains("temp_s0"));
        assert!(!combined.contains("temp_s1"));
        assert!(!combined.contains("sp28"));
        assert!(!combined.contains("do {"));
    }

    #[test]
    fn skips_when_pointer_local_has_unmatched_use() {
        let src = cs(concat!(
            "s32 func_skip(s32 base, s32 i0, s32 i1) {\n",
            "    void *p0;\n",
            "    void *p1;\n",
            "    p0 = base + (i0 * 0x10);\n",
            "    p1 = base + (i1 * 0x10);\n",
            "    use(p0);\n",
            "    return (*(s16 *)((char *)(p1) + 0));\n",
            "}\n",
        ));
        let res = variants(&src, &cs("func_skip"));
        assert!(res.is_empty());
    }
}
