//! Retype scaled byte-offset global array reads and stage a global index into a scalar local.
//!
//! Under IDO 7.1 `-O2`, indexing global arrays directly by a global byte (`D_arr[D_idx]` or
//! `*(f32 *)((u8 *)&D_arr + (D_idx * 4))`) leaves `&D_idx` in `$v0` and allocates fresh temporary
//! registers (`$t7`/`$t9`/`$t1`/`$t3`) for each `lbu` reload and shift (`$t8`/`$t0`/`$t2`/`$t4`).
//! Staging `D_idx` into an existing dead `s32` local (`local = D_idx; ... D_arr[local];`) before
//! each typed array access gives `$v0` to `local`, pushes `&D_idx` to `$v1`, and emits
//! `lbu $v0, ($v1); sll $t7/$t8/$t9/$t0, $v0, 2` on every read.
//!
//! Measured on `aero-fighters-assaul` `func_8028E210` (IDO 7.1 `-O2`):
//! - saved best (`int temp = D_8032AA80 * 4` + scaled byte-offset casts): 50
//! - typed `extern f32[]` arrays alone (`D_80323614[D_8032AA80]`): 75
//! - typed `extern f32[]` arrays + staging `D_8032AA80` into `temp_v0` before each read: 0 (exact match, 104 insns).

use super::c_scan::enclosing_block;
use super::integer_repair_support::{decl_regex, edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "global_array_index_local_stage";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 165,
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

fn scalar_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "int" | "f32" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

fn ws_norm(t: &[char]) -> String {
    let mut out = String::new();
    let mut in_ws = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_ws {
                out.push(' ');
            }
            in_ws = true;
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out.trim().to_string()
}

struct ArrayAccess {
    stmt_start: usize,
    expr_start: usize,
    expr_end: usize,
    sym: String,
    elem_ty: String,
    idx_sym: String,
    /// Optional block-local scaled-temp decl & assign line spans to delete.
    extra_deletes: Vec<(usize, usize)>,
}

fn line_span_with_newline(src: &[char], pos: usize, end: usize) -> (usize, usize) {
    let mut ls = pos;
    while ls > 0 && src[ls - 1] != '\n' {
        ls -= 1;
    }
    let mut le = end;
    while le < src.len() && (src[le] == ' ' || src[le] == '\t') {
        le += 1;
    }
    if le < src.len() && src[le] == '\n' {
        le += 1;
    }
    (ls, le)
}

fn line_indent(src: &[char], pos: usize) -> String {
    let mut ls = pos;
    while ls > 0 && src[ls - 1] != '\n' {
        ls -= 1;
    }
    let mut p = ls;
    while p < pos && (src[p] == ' ' || src[p] == '\t') {
        p += 1;
    }
    src[ls..p].iter().collect()
}

fn local_safe_for_staging(
    clean: &[char],
    local: &str,
    decl_end: usize,
    last_access_end: usize,
    body_end: usize,
) -> bool {
    let esc: String = escape(&cs(local)).iter().collect();
    // Must not be address-taken anywhere in the function.
    let addr_rx = re(&format!(r"(?&)\s*{esc}\b"));
    if addr_rx.search(&clean[decl_end..body_end], 0).is_some() {
        return false;
    }
    // Must not appear anywhere between its declaration and the end of the last staged access.
    let word_rx = re(&format!(r"\b{esc}\b"));
    if decl_end < last_access_end && word_rx.search(&clean[decl_end..last_access_end], 0).is_some() {
        return false;
    }
    // After the last staged access, either never used or first occurrence is a plain assignment
    // `local = <rhs>;` whose RHS does not mention `local`.
    let after = &clean[last_access_end..body_end];
    let Some(first) = word_rx.search(after, 0) else {
        return true;
    };
    let (fs, fe) = span(&first, 0);
    // Check that immediately after `local` is `=` (not `==`).
    let assign_rx = re(r"\s*=(?!=)([^;]*);");
    let Some(am) = assign_rx.match_at(after, fe) else {
        return false;
    };
    // Check that `local` is at the start of a statement (preceded only by whitespace / `;` / `{` / `}`).
    let mut p = fs;
    while p > 0 && crate::scan::py_isspace(after[p - 1]) {
        p -= 1;
    }
    if p > 0 && !matches!(after[p - 1], ';' | '{' | '}') {
        return false;
    }
    let rhs = group(after, &am, 1);
    word_rx.search(rhs, 0).is_none()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_lo = part.opening + 1;
    let body_hi = part.end;

    // 1. Collect extern scalar globals (potential index variables) and extern array/symbol decls
    //    before the function.
    let extern_scalar_rx = re(&format!(
        r"extern\s+(?:const\s+)?(?:u8|s8|u16|s16|u32|s32|int|char|short|unsigned\s+char|signed\s+char)\s+({IDENT})\s*;"
    ));
    let mut extern_scalars: BTreeSet<String> = BTreeSet::new();
    for m in finditer(&extern_scalar_rx, clean, 0, part.opening) {
        extern_scalars.insert(to_string(group(clean, &m, 1)));
    }
    if extern_scalars.is_empty() {
        return vec![];
    }

    // Extern declarations eligible to be retyped to `extern T SYM[];`.
    let extern_any_rx = re(&format!(
        r"extern\s+(?:[A-Za-z_]\w*\s+)+({IDENT})\s*(\[\s*\])?\s*;"
    ));
    let mut extern_decls: BTreeMap<String, (usize, usize, bool)> = BTreeMap::new();
    for m in finditer(&extern_any_rx, clean, 0, part.opening) {
        let sym = to_string(group(clean, &m, 1));
        let (ds, de) = span(&m, 0);
        let is_arr = m[4].is_some();
        extern_decls.insert(sym, (ds, de, is_arr));
    }

    // 2. Find top-level scalar integer locals in the function body.
    let mut top_locals: Vec<(String, usize)> = Vec::new();
    for m in finditer(&decl_regex(), clean, body_lo, body_hi) {
        let kind = ws_norm(group(clean, &m, 1));
        if !matches!(kind.as_str(), "s32" | "int" | "u32" | "unsigned int") {
            continue;
        }
        let Ok(enc) = enclosing_block(clean, m[0].unwrap() as isize, body_lo as isize)
            .ok_or(())
        else {
            continue;
        };
        if enc < 0 {
            let local_name = to_string(group(clean, &m, 2));
            top_locals.push((local_name, m[1].unwrap()));
        }
    }
    if top_locals.is_empty() {
        return vec![];
    }

    // 3. Find block-local scaled index temps: `int T;` ... `T = IDX * STRIDE;`
    let block_temp_decl_rx = re_m(&format!(
        r"^[ \t]*(?:int|s32|u32)\s+({IDENT})\s*;"
    ));
    let mut block_temp_decls: BTreeMap<String, Vec<(usize, usize)>> = BTreeMap::new();
    for m in finditer(&block_temp_decl_rx, clean, body_lo, body_hi) {
        let tname = to_string(group(clean, &m, 1));
        let Ok(enc) = enclosing_block(clean, m[0].unwrap() as isize, body_lo as isize)
            .ok_or(())
        else {
            continue;
        };
        if enc >= 0 {
            let (ds, de) = span(&m, 0);
            block_temp_decls
                .entry(tname)
                .or_default()
                .push(line_span_with_newline(source, ds, de));
        }
    }

    let scaled_assign_rx = re_m(&format!(
        r"^[ \t]*({IDENT})\s*=\s*({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|[0-9]+)\s*;"
    ));
    let mut temp_bindings: BTreeMap<String, (String, usize, (usize, usize))> = BTreeMap::new();
    for m in finditer(&scaled_assign_rx, clean, body_lo, body_hi) {
        let tname = to_string(group(clean, &m, 1));
        let idx_sym = to_string(group(clean, &m, 2));
        let Some(stride) = parse_int(&to_string(group(clean, &m, 3))) else {
            continue;
        };
        if block_temp_decls.contains_key(&tname) && extern_scalars.contains(&idx_sym) {
            let (as_, ae) = span(&m, 0);
            temp_bindings.insert(
                tname,
                (idx_sym, stride, line_span_with_newline(source, as_, ae)),
            );
        }
    }

    // 4. Scan statements in the function body for:
    //    (a) `*(T *)((u8 *)&SYM + (IDX * STRIDE))`
    //    (b) `*(T *)((u8 *)&SYM + TEMP)` where TEMP = IDX * STRIDE
    //    (c) `SYM[IDX]` where SYM is an extern array and IDX is an extern scalar
    let stmt_rx = re_m(r"^[ \t]*([^\s;{}][^;\n{}]*;)");
    let direct_scaled_rx = re(&format!(
        r"\*\s*\(\s*(s8|u8|s16|u16|s32|u32|f32|f64)\s*\*\s*\)\s*\(\s*(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?&?\s*({IDENT})\s*\+\s*\(?\s*({IDENT})\s*\*\s*(0x[0-9a-fA-F]+|[0-9]+)\s*\)?\s*\)"
    ));
    let temp_scaled_rx = re(&format!(
        r"\*\s*\(\s*(s8|u8|s16|u16|s32|u32|f32|f64)\s*\*\s*\)\s*\(\s*(?:\(\s*(?:u8|s8|char)\s*\*\s*\)\s*)?&?\s*({IDENT})\s*\+\s*({IDENT})\s*\)"
    ));
    let arr_idx_rx = re(&format!(r"\b({IDENT})\s*\[\s*({IDENT})\s*\]"));

    let mut accesses_by_idx: BTreeMap<String, Vec<ArrayAccess>> = BTreeMap::new();
    for st in finditer(&stmt_rx, clean, body_lo, body_hi) {
        let (st_start, st_end) = span(&st, 1);

        if let Some(m) = direct_scaled_rx.search(clean, st_start) {
            let (es, ee) = span(&m, 0);
            if ee <= st_end {
                let ty = to_string(group(clean, &m, 1));
                let sym = to_string(group(clean, &m, 2));
                let idx = to_string(group(clean, &m, 3));
                let stride = parse_int(&to_string(group(clean, &m, 4)));
                if extern_scalars.contains(&idx)
                    && extern_decls.contains_key(&sym)
                    && stride.is_some()
                    && stride == scalar_size(&ty)
                {
                    accesses_by_idx.entry(idx.clone()).or_default().push(ArrayAccess {
                        stmt_start: st_start,
                        expr_start: es,
                        expr_end: ee,
                        sym,
                        elem_ty: ty,
                        idx_sym: idx,
                        extra_deletes: vec![],
                    });
                    continue;
                }
            }
        }

        if let Some(m) = temp_scaled_rx.search(clean, st_start) {
            let (es, ee) = span(&m, 0);
            if ee <= st_end {
                let ty = to_string(group(clean, &m, 1));
                let sym = to_string(group(clean, &m, 2));
                let tname = to_string(group(clean, &m, 3));
                if let Some((idx, stride, assign_span)) = temp_bindings.get(&tname) {
                    if extern_decls.contains_key(&sym) && Some(*stride) == scalar_size(&ty) {
                        let mut extra = vec![*assign_span];
                        if let Some(decls) = block_temp_decls.get(&tname) {
                            if decls.len() == 1 {
                                extra.push(decls[0]);
                            }
                        }
                        accesses_by_idx.entry(idx.clone()).or_default().push(ArrayAccess {
                            stmt_start: st_start,
                            expr_start: es,
                            expr_end: ee,
                            sym,
                            elem_ty: ty,
                            idx_sym: idx.clone(),
                            extra_deletes: extra,
                        });
                        continue;
                    }
                }
            }
        }

        if let Some(m) = arr_idx_rx.search(clean, st_start) {
            let (es, ee) = span(&m, 0);
            if ee <= st_end {
                let sym = to_string(group(clean, &m, 1));
                let idx = to_string(group(clean, &m, 2));
                if extern_scalars.contains(&idx) {
                    if let Some(&(_, _, true)) = extern_decls.get(&sym) {
                        accesses_by_idx.entry(idx.clone()).or_default().push(ArrayAccess {
                            stmt_start: st_start,
                            expr_start: es,
                            expr_end: ee,
                            sym,
                            elem_ty: String::new(),
                            idx_sym: idx,
                            extra_deletes: vec![],
                        });
                    }
                }
            }
        }
    }

    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(to_string(source));

    for (idx_sym, accesses) in &accesses_by_idx {
        if accesses.len() < 2 {
            continue;
        }
        let last_end = accesses.iter().map(|a| a.expr_end).max().unwrap_or(body_lo);

        for (local_name, decl_end) in &top_locals {
            if !local_safe_for_staging(clean, local_name, *decl_end, last_end, body_hi) {
                continue;
            }
            let mut edits: Vec<Edit> = Vec::new();
            let mut retyped: BTreeSet<String> = BTreeSet::new();
            let mut deleted_spans: BTreeSet<(usize, usize)> = BTreeSet::new();

            for acc in accesses {
                if !acc.elem_ty.is_empty() && retyped.insert(acc.sym.clone()) {
                    if let Some(&(ds, de, _)) = extern_decls.get(&acc.sym) {
                        edits.push((
                            ds,
                            de,
                            cs(&format!("extern {} {}[];", acc.elem_ty, acc.sym)),
                        ));
                    }
                }
                for &dspan in &acc.extra_deletes {
                    if deleted_spans.insert(dspan) {
                        edits.push((dspan.0, dspan.1, vec![]));
                    }
                }
                let indent = line_indent(source, acc.stmt_start);
                edits.push((
                    acc.stmt_start,
                    acc.stmt_start,
                    cs(&format!("{local_name} = {idx_sym};\n{indent}")),
                ));
                edits.push((
                    acc.expr_start,
                    acc.expr_end,
                    cs(&format!("{}[{local_name}]", acc.sym)),
                ));
            }

            let cand = edit(source, &edits);
            let key = to_string(&cand);
            if seen.insert(key) {
                out.push((cs(FAMILY), cand));
                if out.len() >= 4 {
                    return out;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "global_array_index_local_stage.variants" {
        return None;
    }
    let [source, name] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_BEST: &str = "\
extern M2C_UNK D_80323614;
extern M2C_UNK D_8032363C;
extern u8 D_8032AA80;

void func_test(void *arg0) {
    s32 temp_v0;

    if (D_8032AA80 == 0x10) {
        int temp;
        M2C_FIELD(arg0, f32 *, 0xCC) = 0.0f;
        temp = D_8032AA80 * 4;
        M2C_FIELD(arg0, f32 *, 0xD4) = *(f32 *)((u8 *)&D_80323614 + temp);
        M2C_FIELD(arg0, f32 *, 0xD8) = *(f32 *)((u8 *)&D_8032363C + (D_8032AA80 * 4));
    } else {
        M2C_FIELD(arg0, f32 *, 0xCC) = 0.0f;
        M2C_FIELD(arg0, f32 *, 0xD4) = *(f32 *)((u8 *)&D_80323614 + (D_8032AA80 * 4));
        M2C_FIELD(arg0, f32 *, 0xD8) = *(f32 *)((u8 *)&D_8032363C + (D_8032AA80 * 4));
    }
    temp_v0 = func_8021BA90();
    M2C_FIELD(arg0, s32 *, 0xC8) = temp_v0;
}
";

    #[test]
    fn retypes_scaled_globals_and_stages_into_dead_local() {
        let res = variants(&cs(SAMPLE_BEST), &cs("func_test"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert!(out.contains("extern f32 D_80323614[];"), "got:\n{out}");
        assert!(out.contains("extern f32 D_8032363C[];"), "got:\n{out}");
        assert!(!out.contains("int temp;"), "got:\n{out}");
        assert!(!out.contains("temp = D_8032AA80 * 4;"), "got:\n{out}");
        assert_eq!(out.matches("temp_v0 = D_8032AA80;").count(), 4, "got:\n{out}");
        assert_eq!(out.matches("D_80323614[temp_v0]").count(), 2, "got:\n{out}");
        assert_eq!(out.matches("D_8032363C[temp_v0]").count(), 2, "got:\n{out}");
    }

    #[test]
    fn stages_already_typed_global_arrays() {
        let src = "\
extern f32 D_80323614[];
extern f32 D_8032363C[];
extern u8 D_8032AA80;

void func_test(f32 *arg0) {
    s32 temp_v0;
    arg0[0] = D_80323614[D_8032AA80];
    arg0[1] = D_8032363C[D_8032AA80];
    temp_v0 = 1;
    arg0[2] = (f32)temp_v0;
}
";
        let res = variants(&cs(src), &cs("func_test"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert_eq!(out.matches("temp_v0 = D_8032AA80;").count(), 2, "got:\n{out}");
        assert!(out.contains("D_80323614[temp_v0]"), "got:\n{out}");
        assert!(out.contains("D_8032363C[temp_v0]"), "got:\n{out}");
    }

    #[test]
    fn skips_live_local_and_single_access() {
        let live = "\
extern f32 D_80323614[];
extern u8 D_8032AA80;
void func_test(f32 *arg0) {
    s32 temp_v0;
    temp_v0 = 5;
    arg0[0] = D_80323614[D_8032AA80];
    arg0[1] = D_80323614[D_8032AA80];
    arg0[2] = (f32)temp_v0;
}
";
        assert!(variants(&cs(live), &cs("func_test")).is_empty());

        let single = "\
extern f32 D_80323614[];
extern u8 D_8032AA80;
void func_test(f32 *arg0) {
    s32 temp_v0;
    arg0[0] = D_80323614[D_8032AA80];
    temp_v0 = 1;
}
";
        assert!(variants(&cs(single), &cs("func_test")).is_empty());
    }
}
