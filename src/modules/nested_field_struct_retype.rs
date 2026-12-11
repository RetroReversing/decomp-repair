//! Rust-only repair: retype two-level nested `M2C_FIELD` pointer chains into typed outer/inner structs.
//!
//! Under IDO 7.1 `-O2`, an outer pointer `base` whose inner pointer `M2C_FIELD(base, s8 **, off1)` is
//! repeatedly dereferenced (`M2C_FIELD(M2C_FIELD(base, s8 **, off1), f32 *, off2)`) and passed via a
//! reused outer temporary `temp_a0 = M2C_FIELD(base, s8 **, off1)` causes IDO to allocate `$v0` instead
//! of `$a0` for `temp_a0` in a branch where `temp_a0` is only dereferenced (not passed as arg0 to a call).
//! Retyping `base` and its inner pointer into typed structs (`Outer` with `Inner *unk_OFF1`, and `Inner`
//! with typed fields including `f32[16]` matrices when `+0x30/+0x34/+0x38` float writes follow a base
//! offset), inlining the outer `temp_a0` call assignments, and staging an inner-block `Inner *p = base->unk_OFF1;`
//! where an `else` block reads an inner field through `temp` before a second `M2C_FIELD` read lets IDO
//! allocate `$a0` and match byte-identically (20 -> 0 on an N64 IDO 7.1 function).
use std::collections::{BTreeMap, BTreeSet};

use super::cs;
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{group, re};
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_field_struct_retype",
    families: &["nested_field_struct_retype"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nested_field_struct_retype";

type Text = Vec<char>;

fn t(x: &[char]) -> String {
    x.iter().collect()
}

fn regex_escape(s: &str) -> String {
    t(&super::escape(&cs(s)))
}

fn parse_offset(raw: &str) -> Option<u32> {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u32>().ok()
    }
}

fn scalar_size(ty: &str) -> Option<u32> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "M2C_UNK" | "M2C_UNK32" => Some(4),
        "f64" | "double" | "s64" | "u64" => Some(8),
        s if s.ends_with('*') => Some(4),
        _ => None,
    }
}

fn clean_ptr_elem_type(ptr_ty: &str) -> Option<String> {
    let trimmed = ptr_ty.trim();
    let base = trimmed.strip_suffix('*')?.trim();
    if base.is_empty() {
        return None;
    }
    if base == "M2C_UNK *" {
        return Some("void *".to_string());
    }
    Some(base.to_string())
}

#[derive(Clone, Debug)]
struct FieldSpec {
    ty: String,
    name: String,
    size: u32,
    is_array: bool,
}

fn build_struct_typedef(struct_name: &str, fields: &BTreeMap<u32, FieldSpec>) -> Option<String> {
    let mut out = String::from("typedef struct {\n");
    let mut cursor: u32 = 0;
    let mut pad_idx = 0usize;
    for (&off, spec) in fields {
        if off < cursor {
            return None;
        }
        if off > cursor {
            out.push_str(&format!("    u8 pad_{pad_idx}[0x{:X}];\n", off - cursor));
            pad_idx += 1;
        }
        if spec.is_array {
            out.push_str(&format!("    {} {}[16];\n", spec.ty, spec.name));
        } else if spec.ty.ends_with('*') {
            out.push_str(&format!("    {}{};\n", spec.ty, spec.name));
        } else {
            out.push_str(&format!("    {} {};\n", spec.ty, spec.name));
        }
        cursor = off.checked_add(spec.size)?;
    }
    out.push_str(&format!("}} {struct_name};\n"));
    Some(out)
}

fn find_func_span(src: &str, func_name: &str) -> Option<(usize, usize, usize)> {
    let pat = re(&format!(
        r"(?m)^[ \t]*[A-Za-z_][A-Za-z0-9_ \t\*]*\b{}\s*\(([^)]*)\)\s*\{{",
        regex_escape(func_name)
    ));
    let chars = cs(src);
    let m = pat.search(&chars, 0)?;
    let start_char = m[0]?;
    let brace_open_char = m[1]?.checked_sub(1)?;
    let mut depth = 0i32;
    let mut end_char = None;
    for (idx, &ch) in chars.iter().enumerate().skip(brace_open_char) {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth == 0 {
                end_char = Some(idx + 1);
                break;
            }
        }
    }
    let end_char = end_char?;
    let to_byte = |ci: usize| src.char_indices().nth(ci).map(|(b, _)| b).unwrap_or(src.len());
    Some((to_byte(start_char), to_byte(brace_open_char), to_byte(end_char)))
}

fn rewrite_nested_struct(src: &str, func_name: &str) -> Option<String> {
    if !src.contains("M2C_FIELD(") {
        return None;
    }
    let (fn_start, brace_open, fn_end) = find_func_span(src, func_name)?;
    let header = &src[fn_start..brace_open];
    let body = &src[brace_open..fn_end];

    // Find nested inner-pointer pattern: M2C_FIELD(M2C_FIELD(base, s8 **, off1), T *, off2)
    let nested_re = re(&format!(
        r"M2C_FIELD\s*\(\s*M2C_FIELD\s*\(\s*({IDENT})\s*,\s*(?:s8|u8|char)\s*\*\*\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*,\s*([^,()]+?\*)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)"
    ));
    let body_chars = cs(body);
    let mut base_off_counts: BTreeMap<(String, u32), usize> = BTreeMap::new();
    for m in nested_re.find_all(&body_chars) {
        let base = t(group(&body_chars, &m, 1));
        if let Some(off1) = parse_offset(&t(group(&body_chars, &m, 2))) {
            *base_off_counts.entry((base, off1)).or_insert(0) += 1;
        }
    }
    let ((base_var, inner_off), _) = base_off_counts.into_iter().max_by_key(|(_, c)| *c)?;

    // Determine if base_var is a copy of a parameter (`base_var = param;`) or a parameter itself.
    let copy_re = re(&format!(
        r"(?m)^\s*{}\s*=\s*({IDENT})\s*;",
        regex_escape(&base_var)
    ));
    let param_var = copy_re
        .search(&body_chars, 0)
        .map(|m| t(group(&body_chars, &m, 1)))
        .unwrap_or_else(|| base_var.clone());

    // Check parameter exists in header as `void *param` / `s8 *param` / `u8 *param`.
    let param_decl_re = re(&format!(
        r"\b(?:void|s8|u8|char)\s*\*\s*{}\b",
        regex_escape(&param_var)
    ));
    let header_chars = cs(header);
    if param_decl_re.search(&header_chars, 0).is_none() {
        return None;
    }

    // Find any local temp assigned `temp = M2C_FIELD(base_var, s8 **, inner_off);`.
    let temp_assign_re = re(&format!(
        r"(?m)^([ \t]*)({IDENT})\s*=\s*M2C_FIELD\s*\(\s*{}\s*,\s*(?:s8|u8|char)\s*\*\*\s*,\s*0x{:X}\s*\)\s*;",
        regex_escape(&base_var),
        inner_off
    ));
    let temp_var = temp_assign_re
        .search(&body_chars, 0)
        .map(|m| t(group(&body_chars, &m, 2)));

    // Collect outer fields accessed on `base_var`.
    let outer_field_re = re(&format!(
        r"M2C_FIELD\s*\(\s*{}\s*,\s*([^,()]+?\*)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)",
        regex_escape(&base_var)
    ));
    let mut outer_fields: BTreeMap<u32, FieldSpec> = BTreeMap::new();
    let outer_name = format!("NestedOuter_{func_name}");
    let inner_name = format!("NestedInner_{func_name}");
    outer_fields.insert(
        inner_off,
        FieldSpec {
            ty: format!("{inner_name} *"),
            name: format!("unk_{inner_off:X}"),
            size: 4,
            is_array: false,
        },
    );
    for m in outer_field_re.find_all(&body_chars) {
        let ptr_ty = t(group(&body_chars, &m, 1));
        let Some(off) = parse_offset(&t(group(&body_chars, &m, 2))) else {
            continue;
        };
        if off == inner_off || outer_fields.contains_key(&off) {
            continue;
        }
        let elem_ty = clean_ptr_elem_type(&ptr_ty)?;
        let sz = scalar_size(&elem_ty)?;
        outer_fields.insert(
            off,
            FieldSpec {
                ty: elem_ty,
                name: format!("unk_{off:X}"),
                size: sz,
                is_array: false,
            },
        );
    }

    // Collect inner scalar fields from nested M2C_FIELD and from temp_var M2C_FIELD.
    let mut inner_scalars: BTreeMap<u32, (String, u32)> = BTreeMap::new();
    for m in nested_re.find_all(&body_chars) {
        if t(group(&body_chars, &m, 1)) != base_var {
            continue;
        }
        if parse_offset(&t(group(&body_chars, &m, 2))) != Some(inner_off) {
            continue;
        }
        let ptr_ty = t(group(&body_chars, &m, 3));
        let Some(off2) = parse_offset(&t(group(&body_chars, &m, 4))) else {
            continue;
        };
        let elem_ty = clean_ptr_elem_type(&ptr_ty)?;
        let sz = scalar_size(&elem_ty)?;
        inner_scalars.entry(off2).or_insert((elem_ty, sz));
    }
    if let Some(ref tv) = temp_var {
        let tv_field_re = re(&format!(
            r"M2C_FIELD\s*\(\s*{}\s*,\s*([^,()]+?\*)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)",
            regex_escape(tv)
        ));
        for m in tv_field_re.find_all(&body_chars) {
            let ptr_ty = t(group(&body_chars, &m, 1));
            let Some(off2) = parse_offset(&t(group(&body_chars, &m, 2))) else {
                continue;
            };
            let elem_ty = clean_ptr_elem_type(&ptr_ty)?;
            let sz = scalar_size(&elem_ty)?;
            inner_scalars.entry(off2).or_insert((elem_ty, sz));
        }
    }

    // Collect inner address offsets (`M2C_FIELD(base, s8 **, inner_off) + off2` and `temp + off2`).
    let mut addr_offsets: BTreeSet<u32> = BTreeSet::new();
    let inner_plus_re = re(&format!(
        r"M2C_FIELD\s*\(\s*{}\s*,\s*(?:s8|u8|char)\s*\*\*\s*,\s*0x{:X}\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)",
        regex_escape(&base_var),
        inner_off
    ));
    for m in inner_plus_re.find_all(&body_chars) {
        if let Some(off2) = parse_offset(&t(group(&body_chars, &m, 1))) {
            addr_offsets.insert(off2);
        }
    }
    if let Some(ref tv) = temp_var {
        let tv_plus_re = re(&format!(
            r"\b{}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)",
            regex_escape(tv)
        ));
        for m in tv_plus_re.find_all(&body_chars) {
            if let Some(off2) = parse_offset(&t(group(&body_chars, &m, 1))) {
                addr_offsets.insert(off2);
            }
        }
    }

    // Detect f32[16] matrix fields: an addr_offset `base_off` where f32 scalar writes exist within [base_off, base_off + 0x40).
    let mut mtx_bases: BTreeSet<u32> = BTreeSet::new();
    for &ao in &addr_offsets {
        let has_inner_f32 = inner_scalars
            .iter()
            .any(|(&off2, (ty, _))| ty == "f32" && off2 >= ao && off2 < ao.saturating_add(0x40) && (off2 - ao) % 4 == 0);
        if has_inner_f32 {
            mtx_bases.insert(ao);
        }
    }

    let mut inner_fields: BTreeMap<u32, FieldSpec> = BTreeMap::new();
    for &mb in &mtx_bases {
        inner_fields.insert(
            mb,
            FieldSpec {
                ty: "f32".to_string(),
                name: format!("mtx_{mb:X}"),
                size: 64,
                is_array: true,
            },
        );
    }
    for (&off2, (ty, sz)) in &inner_scalars {
        if mtx_bases.iter().any(|&mb| off2 >= mb && off2 < mb + 64) {
            continue;
        }
        inner_fields.insert(
            off2,
            FieldSpec {
                ty: ty.clone(),
                name: format!("unk_{off2:X}"),
                size: *sz,
                is_array: false,
            },
        );
    }
    if inner_fields.is_empty() {
        return None;
    }

    let inner_typedef = build_struct_typedef(&inner_name, &inner_fields)?;
    let outer_typedef = build_struct_typedef(&outer_name, &outer_fields)?;

    // Rewrite header parameter type.
    let mut new_header = header.to_string();
    for raw_ty in ["void *", "s8 *", "u8 *", "char *"] {
        let from = format!("{raw_ty}{param_var}");
        if new_header.contains(&from) {
            new_header = new_header.replacen(&from, &format!("{outer_name} *{param_var}"), 1);
            break;
        }
        let from_sp = format!("{raw_ty} {param_var}");
        if new_header.contains(&from_sp) {
            new_header = new_header.replacen(&from_sp, &format!("{outer_name} *{param_var}"), 1);
            break;
        }
    }

    let mut new_body = body.to_string();

    // Retype local `base_var` declaration if `base_var != param_var`.
    if base_var != param_var {
        for raw_ty in ["void *", "s8 *", "u8 *", "char *"] {
            let from = format!("{raw_ty}{base_var};");
            if new_body.contains(&from) {
                new_body = new_body.replacen(&from, &format!("{outer_name} *{base_var};"), 1);
                break;
            }
        }
    }

    let inner_expr = format!("{base_var}->unk_{inner_off:X}");

    // Rewrite `do { func(temp, A, (s32) (temp + OFF)); } while (0);` and plain `temp = ...; func(temp, ...);`.
    if let Some(ref tv) = temp_var {
        let call_with_temp_re = re(&format!(
            r"(?m)^([ \t]*){}\s*=\s*M2C_FIELD\s*\(\s*{}\s*,\s*(?:s8|u8|char)\s*\*\*\s*,\s*0x{:X}\s*\)\s*;\n[ \t]*(?:do\s*\{{\s*)?({IDENT})\s*\(\s*{}\s*,\s*([^,\n]+?)\s*,\s*\(\s*s32\s*\)\s*\(\s*{}\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)\s*\)\s*;(?:\s*\}}\s*while\s*\(\s*0\s*\)\s*;)?",
            regex_escape(tv),
            regex_escape(&base_var),
            inner_off,
            regex_escape(tv),
            regex_escape(tv),
        ));
        let mut rebuilt = String::new();
        let nb_chars = cs(&new_body);
        let mut last_ci = 0usize;
        for m in call_with_temp_re.find_all(&nb_chars) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            rebuilt.push_str(&t(&nb_chars[last_ci..s]));
            let indent = t(group(&nb_chars, &m, 1));
            let callee = t(group(&nb_chars, &m, 2));
            let mid_arg = t(group(&nb_chars, &m, 3));
            let off_str = t(group(&nb_chars, &m, 4));
            let off2 = parse_offset(&off_str).unwrap_or(0);
            let third_arg = if mtx_bases.contains(&off2) {
                format!("(s32){inner_expr}->mtx_{off2:X}")
            } else {
                format!("(s32)((s8 *){inner_expr} + {off_str})")
            };
            rebuilt.push_str(&format!(
                "{indent}{callee}((s8 *){inner_expr}, {mid_arg}, {third_arg});"
            ));
            last_ci = e;
        }
        rebuilt.push_str(&t(&nb_chars[last_ci..]));
        new_body = rebuilt;

        // Replace remaining `temp = M2C_FIELD(base, s8 **, inner_off);` with inner-block typed local `Inner *p = base->unk_OFF;`.
        let nb_chars2 = cs(&new_body);
        let mut rebuilt2 = String::new();
        let mut last_ci2 = 0usize;
        let mut staged_local = false;
        for m in temp_assign_re.find_all(&nb_chars2) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            rebuilt2.push_str(&t(&nb_chars2[last_ci2..s]));
            let indent = t(group(&nb_chars2, &m, 1));
            rebuilt2.push_str(&format!("{indent}{inner_name} *__nested_p = {inner_expr};"));
            staged_local = true;
            last_ci2 = e;
        }
        rebuilt2.push_str(&t(&nb_chars2[last_ci2..]));
        new_body = rebuilt2;

        if staged_local {
            // Rewrite M2C_FIELD(temp, T *, off2) -> __nested_p->unk_OFF2 (or mtx_BASE[idx]).
            let tv_field_re = re(&format!(
                r"M2C_FIELD\s*\(\s*{}\s*,\s*([^,()]+?\*)\s*,\s*(0x[0-9A-Fa-f]+|\d+)\s*\)",
                regex_escape(tv)
            ));
            let nb_chars3 = cs(&new_body);
            let mut rebuilt3 = String::new();
            let mut last_ci3 = 0usize;
            for m in tv_field_re.find_all(&nb_chars3) {
                let s = m[0].unwrap();
                let e = m[1].unwrap();
                rebuilt3.push_str(&t(&nb_chars3[last_ci3..s]));
                if let Some(off2) = parse_offset(&t(group(&nb_chars3, &m, 2))) {
                    if let Some(&mb) = mtx_bases.iter().find(|&&mb| off2 >= mb && off2 < mb + 64) {
                        rebuilt3.push_str(&format!("__nested_p->mtx_{mb:X}[{}]", (off2 - mb) / 4));
                    } else if inner_fields.contains_key(&off2) {
                        rebuilt3.push_str(&format!("__nested_p->unk_{off2:X}"));
                    } else {
                        rebuilt3.push_str(&t(&nb_chars3[s..e]));
                    }
                } else {
                    rebuilt3.push_str(&t(&nb_chars3[s..e]));
                }
                last_ci3 = e;
            }
            rebuilt3.push_str(&t(&nb_chars3[last_ci3..]));
            new_body = rebuilt3;
        }

        // Remove temp_var's top-level declaration if no longer referenced.
        let tv_ref_re = re(&format!(r"\b{}\b", regex_escape(tv)));
        let tv_decl_re = re(&format!(
            r"(?m)^[ \t]*(?:s8|u8|char|void)\s*\*\s*{}\s*;\n",
            regex_escape(tv)
        ));
        let nb_no_decl = {
            let c = cs(&new_body);
            if let Some(m) = tv_decl_re.search(&c, 0) {
                let mut s = t(&c[..m[0].unwrap()]);
                s.push_str(&t(&c[m[1].unwrap()..]));
                s
            } else {
                new_body.clone()
            }
        };
        if tv_ref_re.search(&cs(&nb_no_decl), 0).is_none() {
            new_body = nb_no_decl;
        }
    }

    // Rewrite nested M2C_FIELD(M2C_FIELD(base, s8 **, inner_off), T *, off2).
    {
        let nb_chars = cs(&new_body);
        let mut rebuilt = String::new();
        let mut last_ci = 0usize;
        for m in nested_re.find_all(&nb_chars) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            rebuilt.push_str(&t(&nb_chars[last_ci..s]));
            if t(group(&nb_chars, &m, 1)) == base_var
                && parse_offset(&t(group(&nb_chars, &m, 2))) == Some(inner_off)
            {
                if let Some(off2) = parse_offset(&t(group(&nb_chars, &m, 4))) {
                    if let Some(&mb) = mtx_bases.iter().find(|&&mb| off2 >= mb && off2 < mb + 64) {
                        rebuilt.push_str(&format!("{inner_expr}->mtx_{mb:X}[{}]", (off2 - mb) / 4));
                    } else if inner_fields.contains_key(&off2) {
                        rebuilt.push_str(&format!("{inner_expr}->unk_{off2:X}"));
                    } else {
                        rebuilt.push_str(&t(&nb_chars[s..e]));
                    }
                } else {
                    rebuilt.push_str(&t(&nb_chars[s..e]));
                }
            } else {
                rebuilt.push_str(&t(&nb_chars[s..e]));
            }
            last_ci = e;
        }
        rebuilt.push_str(&t(&nb_chars[last_ci..]));
        new_body = rebuilt;
    }

    // Rewrite `(f32 *) (M2C_FIELD(base, s8 **, inner_off) + OFF2)` and `M2C_FIELD(base, s8 **, inner_off) + OFF2`.
    {
        let cast_plus_re = re(&format!(
            r"(?:\(\s*f32\s*\*\s*\)\s*\(\s*)?M2C_FIELD\s*\(\s*{}\s*,\s*(?:s8|u8|char)\s*\*\*\s*,\s*0x{:X}\s*\)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)(?:\s*\))?",
            regex_escape(&base_var),
            inner_off
        ));
        let nb_chars = cs(&new_body);
        let mut rebuilt = String::new();
        let mut last_ci = 0usize;
        for m in cast_plus_re.find_all(&nb_chars) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            let whole = t(&nb_chars[s..e]);
            let had_cast_open = whole.starts_with('(');
            let had_cast_close = whole.ends_with(')');
            // Only consume trailing `)` if we also matched the opening `(`.
            let actual_e = if !had_cast_open && had_cast_close {
                e - 1
            } else {
                e
            };
            rebuilt.push_str(&t(&nb_chars[last_ci..s]));
            let off_str = t(group(&nb_chars, &m, 1));
            let off2 = parse_offset(&off_str).unwrap_or(0);
            if mtx_bases.contains(&off2) {
                rebuilt.push_str(&format!("{inner_expr}->mtx_{off2:X}"));
            } else {
                rebuilt.push_str(&format!("(s8 *){inner_expr} + {off_str}"));
            }
            last_ci = actual_e;
        }
        rebuilt.push_str(&t(&nb_chars[last_ci..]));
        new_body = rebuilt;
    }

    // Rewrite remaining outer `M2C_FIELD(base, T *, off)`.
    {
        let nb_chars = cs(&new_body);
        let mut rebuilt = String::new();
        let mut last_ci = 0usize;
        for m in outer_field_re.find_all(&nb_chars) {
            let s = m[0].unwrap();
            let e = m[1].unwrap();
            rebuilt.push_str(&t(&nb_chars[last_ci..s]));
            if let Some(off) = parse_offset(&t(group(&nb_chars, &m, 2))) {
                if off == inner_off {
                    rebuilt.push_str(&format!("(s8 *){inner_expr}"));
                } else if outer_fields.contains_key(&off) {
                    rebuilt.push_str(&format!("{base_var}->unk_{off:X}"));
                } else {
                    rebuilt.push_str(&t(&nb_chars[s..e]));
                }
            } else {
                rebuilt.push_str(&t(&nb_chars[s..e]));
            }
            last_ci = e;
        }
        rebuilt.push_str(&t(&nb_chars[last_ci..]));
        new_body = rebuilt;
    }

    let mut result = String::with_capacity(src.len() + inner_typedef.len() + outer_typedef.len() + 64);
    result.push_str(&src[..fn_start]);
    result.push_str(&inner_typedef);
    result.push('\n');
    result.push_str(&outer_typedef);
    result.push('\n');
    result.push_str(&new_header);
    result.push_str(&new_body);
    result.push_str(&src[fn_end..]);
    if result == src {
        None
    } else {
        Some(result)
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let src = t(source);
    let fn_name = t(name);
    let mut out = vec![];
    if let Some(rewritten) = rewrite_nested_struct(&src, &fn_name) {
        out.push((FAMILY.to_string(), cs(&rewritten)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_field_struct_retype.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f_call(s8 *, s32, s32);
void f_id(float *);
void f_ext(s8 *);
u8 f_chk(void *);

s32 func_test(void *arg0, f32 arg1) {
    void *arg0_copy;
    f32 arg1_copy;
    s8 *temp_a0;

    arg0_copy = arg0;
    arg1_copy = arg1;
    if (f_chk(M2C_FIELD(arg0_copy, M2C_UNK **, 0x74)) == 0) {
        f_id(M2C_FIELD(arg0_copy, s8 **, 0x14) + 0x65B8);
        M2C_FIELD(M2C_FIELD(arg0_copy, s8 **, 0x14), f32 *, 0x65E8) = -1000.0f;
        M2C_FIELD(M2C_FIELD(arg0_copy, s8 **, 0x14), f32 *, 0x65EC) = 0.0f;
        M2C_FIELD(M2C_FIELD(arg0_copy, s8 **, 0x14), f32 *, 0x65F0) = 400.0f;
        temp_a0 = M2C_FIELD(arg0_copy, s8 **, 0x14);
        do { f_call(temp_a0, 6, (s32) (temp_a0 + 0x65B8)); } while (0);
        f_ext(M2C_FIELD(arg0_copy, s8 **, 0x14));
    } else {
        temp_a0 = M2C_FIELD(arg0_copy, s8 **, 0x14);
        if (((M2C_FIELD(temp_a0, f32 *, 0x32AC) - 1.0f) <= arg1_copy) && (M2C_FIELD(M2C_FIELD(arg0_copy, s8 **, 0x14), f32 *, 0x32AC) < 1000.0f)) {
            f_ext(M2C_FIELD(arg0_copy, s8 **, 0x14));
        }
    }
    return 1;
}
"#;

    #[test]
    fn retypes_nested_m2c_fields_and_stages_else_pointer() {
        let res = variants(&cs(SRC), &cs("func_test"));
        assert_eq!(res.len(), 1);
        let child = t(&res[0].1);
        assert!(child.contains("typedef struct {"), "{child}");
        assert!(child.contains("NestedInner_func_test *unk_14;"), "{child}");
        assert!(child.contains("f32 mtx_65B8[16];"), "{child}");
        assert!(child.contains("arg0_copy->unk_14->mtx_65B8[12] = -1000.0f;"), "{child}");
        assert!(child.contains("f_call((s8 *)arg0_copy->unk_14, 6, (s32)arg0_copy->unk_14->mtx_65B8);"), "{child}");
        assert!(child.contains("NestedInner_func_test *__nested_p = arg0_copy->unk_14;"), "{child}");
        assert!(child.contains("__nested_p->unk_32AC - 1.0f"), "{child}");
        assert!(child.contains("arg0_copy->unk_14->unk_32AC < 1000.0f"), "{child}");
        assert!(!child.contains("temp_a0"), "{child}");
    }

    #[test]
    fn ignores_functions_without_nested_m2c_fields() {
        let flat = "s32 f(void *a) { return M2C_FIELD(a, s32 *, 0x10); }\n";
        assert!(variants(&cs(flat), &cs("f")).is_empty());
    }
}
