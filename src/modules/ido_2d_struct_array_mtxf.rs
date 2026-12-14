//! Rust-only repair: promote 2D byte-stride `extern char[]` buffers to typed 2D struct arrays,
//! merge split m2c `spXX` 4x4 stack matrices into an 8-byte-aligned `MtxF` union, and rewrite
//! raw display-list cursor writes into block-scoped `Gfx *_g = ptr++` commands.
//!
//! Under IDO 7.1 `-O2`:
//! 1. Double-buffered N64 GBI pools (`LookAt[2][30]`, `Mtx[2][N]`, etc.) decompile in m2c as
//!    `extern char D_BUF[]` indexed with `D_BUF + (idx * 0x3C0) + (slot << 5)` (or hand-shifted
//!    `(((idx << 4) - idx) << 6)`). Writing `* 0x3C0` twice causes IDO to CSE `0x3C0` into a
//!    register and emit `multu`/`mflo`; hand-shifting avoids `multu` but shifts register
//!    allocation by one register. Declaring a typed 2D struct array `Elem D_BUF[][COUNT]` makes
//!    IDO emit shift-add strength reduction (`sll; subu; sll`) at every site with exact registers.
//! 2. A stack-allocated 64-byte `MtxF` (`f32[4][4]`) whose rows are read separately splits in m2c
//!    into multiple `spXX[]` arrays (`sp38[8]`, `sp48[3]`, `sp68[3]`), scrambling stack offsets.
//!    A plain `f32[4][4]` has only 4-byte alignment (shifting the frame by +8 bytes), whereas an
//!    8-byte-aligned `union { f32 mf[4][4]; s64 align; }` (matching libultra's `Mtx`) places it
//!    at the exact 8-byte-aligned frame offset.
//! 3. Raw `temp = DL; DL = temp + 8; *(s32 *)temp = w0; *(u8 **)(temp + 4) = w1;` sequences
//!    inside or outside `do { } while (0)` fences match libultra's `{ Gfx *_g = DL++; ... }`
//!    macro expansion once the extra cursor temps are removed.
//!
//! Measured on `aero-fighters-assaul` `func_802219B8` (IDO 7.1 `-O2`, 93 insns):
//! - saved best (`start/best.c`): score 69 (4 stack, 13 regalloc)
//! - combined child from this family: score 0 (byte-identical).

use super::aero_text::text;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "ido_2d_struct_array_mtxf";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 168,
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

fn gcd(mut a: usize, mut b: usize) -> usize {
    while b != 0 {
        let r = a % b;
        a = b;
        b = r;
    }
    a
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

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    let esc: String = escape(&cs(ident)).iter().collect();
    finditer(&re(&format!(r"\b{esc}\b")), clean, from, to).len()
}

/// Transform 1: merge split m2c `spXX[]` + `spYY[]` local arrays spanning a 64-byte (0x40)
/// stack matrix into a single 8-byte-aligned `union { f32 mf[4][4]; s64 align; }`.
fn merge_split_mtxf(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let clean = &part.clean;
    let body_lo = part.opening + 1;
    let body_hi = part.end;

    // Find local array declarations named `sp<HEX>[N]`.
    let sp_arr_rx = re_m(
        r"^[ \t]*(s32|u32|int|f32)\s+(sp([0-9A-Fa-f]+))\s*\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\]\s*;",
    );
    #[derive(Clone)]
    struct SpArr {
        ty: String,
        name: String,
        off: usize,
        span: (usize, usize),
        line_span: (usize, usize),
        indent: String,
    }
    let mut arrs: Vec<SpArr> = Vec::new();
    for m in finditer(&sp_arr_rx, clean, body_lo, body_hi) {
        let ty = to_string(group(clean, &m, 1));
        let vname = to_string(group(clean, &m, 2));
        let hex_str = to_string(group(clean, &m, 3));
        let Ok(off) = usize::from_str_radix(&hex_str, 16) else {
            continue;
        };
        let (ds, de) = span(&m, 0);
        let ls = line_span_with_newline(src, ds, de);
        let mut p = ls.0;
        while p < ds && (src[p] == ' ' || src[p] == '\t') {
            p += 1;
        }
        let indent = to_string(&src[ls.0..p]);
        arrs.push(SpArr {
            ty,
            name: vname,
            off,
            span: (ds, de),
            line_span: ls,
            indent,
        });
    }
    if arrs.len() < 2 {
        return None;
    }

    arrs.sort_by_key(|a| a.off);
    let base = &arrs[0];
    // Base must be passed by address (bare identifier in a call argument list) and not indexed directly.
    let esc_base: String = escape(&cs(&base.name)).iter().collect();
    let call_pass_rx = re(&format!(r"\(\s*({esc_base})\s*(?:,|\))"));
    let call_passes = finditer(&call_pass_rx, clean, body_lo, body_hi);
    if call_passes.is_empty() {
        return None;
    }
    let idx_base_rx = re(&format!(r"\b{esc_base}\s*\["));
    if !finditer(&idx_base_rx, clean, base.span.1, body_hi).is_empty() {
        return None;
    }

    // Collect sibling arrays within [base.off + 4, base.off + 0x40).
    let mut siblings: Vec<&SpArr> = Vec::new();
    for a in &arrs[1..] {
        if a.off > base.off && a.off < base.off + 0x40 && (a.off - base.off) % 4 == 0 {
            siblings.push(a);
        }
    }
    if siblings.is_empty() {
        return None;
    }

    let mut edits: Vec<Edit> = Vec::new();
    let mut retype_s32_args_to_f32 = false;

    // Verify every use of each sibling is `sib[K]` with constant K fitting in 0x40 bytes.
    for sib in &siblings {
        let esc_sib: String = escape(&cs(&sib.name)).iter().collect();
        let total = count_ident(clean, body_lo, body_hi, &sib.name);
        let use_rx = re(&format!(r"\b{esc_sib}\s*\[\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\]"));
        let uses = finditer(&use_rx, clean, sib.span.1, body_hi);
        if uses.is_empty() || total != 1 + uses.len() {
            return None;
        }
        if sib.ty != "f32" {
            retype_s32_args_to_f32 = true;
        }
        edits.push((sib.line_span.0, sib.line_span.1, vec![]));
        for u in uses {
            let Some(k) = parse_int(&to_string(group(clean, &u, 1))) else {
                return None;
            };
            let byte_off = (sib.off - base.off) + k * 4;
            if byte_off >= 0x40 {
                return None;
            }
            let row = byte_off / 16;
            let col = (byte_off % 16) / 4;
            let (us, ue) = span(&u, 0);
            edits.push((us, ue, cs(&format!("{}.mf[{row}][{col}]", base.name))));
        }
    }

    // Replace base array decl with 8-byte-aligned union local.
    let typedef_name = "__repair_mtxf";
    let need_typedef = !to_string(clean).contains(typedef_name);
    if need_typedef {
        edits.push((
            0,
            0,
            cs(&format!(
                "typedef union {{\n    f32 mf[4][4];\n    s64 align;\n}} {typedef_name};\n"
            )),
        ));
    }
    edits.push((
        base.line_span.0,
        base.line_span.1,
        cs(&format!("{}{typedef_name} {};\n", base.indent, base.name)),
    ));
    for cp in call_passes {
        let (ps, pe) = span(&cp, 1);
        edits.push((ps, pe, cs(&format!("&{}", base.name))));
    }

    // If a sibling was `s32 spXX[3]` passed as args 1..3 of a callee prototype `(void *, s32, s32, s32, f32, ...)`,
    // update those three `s32` parameters to `f32` so MIPS o32 passes the f32 elements in $a1..$a3 without cvt.w.s.
    if retype_s32_args_to_f32 {
        let proto_rx = re(r"(void\s*\*\s*,\s*)s32\s*,\s*s32\s*,\s*s32(\s*,\s*f32)");
        for pm in finditer(&proto_rx, clean, 0, part.opening) {
            let (ps, pe) = span(&pm, 0);
            let p1 = to_string(group(src, &pm, 1));
            let p2 = to_string(group(src, &pm, 2));
            edits.push((ps, pe, cs(&format!("{p1}f32, f32, f32{p2}"))));
        }
    }

    Some(edit(src, &edits))
}

struct StrideSite {
    start: usize,
    end: usize,
    outer_idx: String,
    inner_idx: String,
    outer_stride: usize,
    inner_stride: usize,
    field_off: usize,
}

/// Transform 2: promote 2D byte-stride `extern char BUF[]` into a typed 2D struct array
/// `extern Elem BUF[][COUNT];` and rewrite `BUF + (I * OUTER) + (J << S) [+ OFF]` to
/// `&BUF[I][J]` / `&BUF[I][J].sub[k]`.
fn promote_2d_stride_array(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let clean = &part.clean;
    let body_lo = part.opening + 1;
    let body_hi = part.end;

    // Find `extern char|u8|s8 SYM[];` before the function.
    let ext_rx = re_m(&format!(
        r"^[ \t]*extern\s+(?:char|u8|s8)\s+({IDENT})\s*\[\s*\]\s*;"
    ));
    let mut externs: Vec<(String, (usize, usize))> = Vec::new();
    for m in finditer(&ext_rx, clean, 0, part.opening) {
        let sym = to_string(group(clean, &m, 1));
        externs.push((sym, span(&m, 0)));
    }
    if externs.is_empty() {
        return None;
    }

    let mut all_edits: Vec<Edit> = Vec::new();
    let mut typedefs: Vec<String> = Vec::new();
    let mut changed = false;

    for (sym, (ds, de)) in externs {
        let esc_sym: String = escape(&cs(&sym)).iter().collect();

        // Pattern A: `SYM + (I * OUTER) + (J << SHIFT) [+ OFF]`
        let pat_mul = re(&format!(
            r"\b{esc_sym}\s*\+\s*\(\s*({IDENT})\s*\*\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)\s*\+\s*\(\s*({IDENT})\s*<<\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)(?:\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+))?"
        ));
        // Pattern B: `SYM + (((I << A) - I) << B) + (J << SHIFT) [+ OFF]`
        let pat_shsub = re(&format!(
            r"\b{esc_sym}\s*\+\s*\(\s*\(\s*\(\s*({IDENT})\s*<<\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)\s*-\s*({IDENT})\s*\)\s*<<\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)\s*\+\s*\(\s*({IDENT})\s*<<\s*(0x[0-9A-Fa-f]+|[0-9]+)\s*\)(?:\s*\+\s*(0x[0-9A-Fa-f]+|[0-9]+))?"
        ));

        let mut sites: Vec<StrideSite> = Vec::new();
        for m in finditer(&pat_mul, clean, body_lo, body_hi) {
            let oi = to_string(group(clean, &m, 1));
            let Some(outer) = parse_int(&to_string(group(clean, &m, 2))) else {
                continue;
            };
            let ii = to_string(group(clean, &m, 3));
            let Some(sh) = parse_int(&to_string(group(clean, &m, 4))) else {
                continue;
            };
            if sh == 0 || sh >= 16 {
                continue;
            }
            let inner = 1usize << sh;
            let field_off = if m[10].is_some() {
                parse_int(&to_string(group(clean, &m, 5))).unwrap_or(0)
            } else {
                0
            };
            let (ms, me) = span(&m, 0);
            sites.push(StrideSite {
                start: ms,
                end: me,
                outer_idx: oi,
                inner_idx: ii,
                outer_stride: outer,
                inner_stride: inner,
                field_off,
            });
        }
        for m in finditer(&pat_shsub, clean, body_lo, body_hi) {
            let oi = to_string(group(clean, &m, 1));
            let oi2 = to_string(group(clean, &m, 3));
            if oi != oi2 {
                continue;
            }
            let Some(sh_a) = parse_int(&to_string(group(clean, &m, 2))) else {
                continue;
            };
            let Some(sh_b) = parse_int(&to_string(group(clean, &m, 4))) else {
                continue;
            };
            if sh_a == 0 || sh_a >= 16 || sh_b >= 16 {
                continue;
            }
            let outer = ((1usize << sh_a) - 1) << sh_b;
            let ii = to_string(group(clean, &m, 5));
            let Some(sh) = parse_int(&to_string(group(clean, &m, 6))) else {
                continue;
            };
            if sh == 0 || sh >= 16 {
                continue;
            }
            let inner = 1usize << sh;
            let field_off = if m[14].is_some() {
                parse_int(&to_string(group(clean, &m, 7))).unwrap_or(0)
            } else {
                0
            };
            let (ms, me) = span(&m, 0);
            sites.push(StrideSite {
                start: ms,
                end: me,
                outer_idx: oi,
                inner_idx: ii,
                outer_stride: outer,
                inner_stride: inner,
                field_off,
            });
        }

        if sites.len() < 2 {
            continue;
        }
        // Every occurrence of `sym` in the function body must be covered by these sites.
        if count_ident(clean, body_lo, body_hi, &sym) != sites.len() {
            continue;
        }
        let outer = sites[0].outer_stride;
        let inner = sites[0].inner_stride;
        if outer == 0 || inner == 0 || outer % inner != 0 || outer / inner < 2 {
            continue;
        }
        if !sites
            .iter()
            .all(|s| s.outer_stride == outer && s.inner_stride == inner && s.field_off < inner)
        {
            continue;
        }

        let count = outer / inner;
        let has_sub = sites.iter().any(|s| s.field_off > 0);
        let elem_ty = format!("__repair_elem_{sym}");
        let sub_size = if has_sub {
            sites
                .iter()
                .filter(|s| s.field_off > 0)
                .fold(inner, |acc, s| gcd(acc, s.field_off))
        } else {
            inner
        };

        if has_sub && sub_size < inner && inner % sub_size == 0 {
            let sub_ty = format!("__repair_sub_{sym}");
            let sub_count = inner / sub_size;
            typedefs.push(format!(
                "typedef struct {{ u8 pad[0x{sub_size:X}]; }} {sub_ty};\ntypedef struct {{ {sub_ty} sub[{sub_count}]; }} {elem_ty};\n"
            ));
        } else {
            typedefs.push(format!(
                "typedef struct {{ u8 pad[0x{inner:X}]; }} {elem_ty};\n"
            ));
        }

        all_edits.push((
            ds,
            de,
            cs(&format!("extern {elem_ty} {sym}[][0x{count:X}];")),
        ));

        for s in &sites {
            let expr = if has_sub && sub_size < inner && inner % sub_size == 0 {
                if s.field_off > 0 {
                    let sub_idx = s.field_off / sub_size;
                    format!("&{sym}[{}][{}].sub[{sub_idx}]", s.outer_idx, s.inner_idx)
                } else {
                    format!("&{sym}[{}][{}]", s.outer_idx, s.inner_idx)
                }
            } else {
                format!("&{sym}[{}][{}]", s.outer_idx, s.inner_idx)
            };
            // If immediately preceded by `= ` in a `*(u8 **)(...) = ` store, cast to `(u8 *)` so
            // it compiles even if the Gfx cursor rewrite is not applied.
            let mut p = s.start;
            while p > body_lo && (clean[p - 1] == ' ' || clean[p - 1] == '\t') {
                p -= 1;
            }
            let repl = if p > body_lo && clean[p - 1] == '=' {
                format!("(void *)({expr})")
            } else {
                expr
            };
            all_edits.push((s.start, s.end, cs(&repl)));
        }
        changed = true;
    }

    if !changed {
        return None;
    }
    let prefix: String = typedefs.concat();
    all_edits.push((0, 0, cs(&prefix)));
    Some(edit(src, &all_edits))
}

/// Transform 3: rewrite raw display-list cursor advances (`p = DL; t = p; DL = t + 8; *(s32*)t = W0;
/// *(u8**)(t+4) = W1;`, with optional `do { ... } while (0);`) into block-scoped
/// `{ __repair_gfx *_g = DL++; _g->w0 = W0; _g->w1 = (u32)(W1); }`.
fn rewrite_gfx_cursor_blocks(src: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(src, name)?;
    let clean = &part.clean;
    let body_lo = part.opening + 1;
    let body_hi = part.end;

    // Find `extern u8 *DL;` (or `s8 *`).
    let ext_rx = re_m(&format!(
        r"^[ \t]*extern\s+(?:u8|s8)\s*\*\s*({IDENT})\s*;"
    ));
    let mut dl_syms: Vec<(String, (usize, usize))> = Vec::new();
    for m in finditer(&ext_rx, clean, 0, part.opening) {
        dl_syms.push((to_string(group(clean, &m, 1)), span(&m, 0)));
    }
    if dl_syms.is_empty() {
        return None;
    }

    for (dl, (ds, de)) in dl_syms {
        let esc_dl: String = escape(&cs(&dl)).iter().collect();
        // Match either:
        //   [do {] p = DL; temp = p; DL = temp + 8; [} while (0);]
        //   *(s32 *)temp = W0;
        //   *(u8 **)(temp + 4) = W1;
        // or without intermediate `p`:
        //   [do {] temp = DL; DL = temp + 8; [} while (0);]
        let cmd_rx = re(&format!(
            r"(?m)^([ \t]*)(?:do\s*\{{\s*\n[ \t]*)?(?:({IDENT})\s*=\s*{esc_dl}\s*;\s*\n[ \t]*({IDENT})\s*=\s*\2\s*;\s*\n[ \t]*{esc_dl}\s*=\s*\3\s*\+\s*8\s*;|({IDENT})\s*=\s*{esc_dl}\s*;\s*\n[ \t]*{esc_dl}\s*=\s*\4\s*\+\s*8\s*;)(?:\s*\n[ \t]*\}}\s*while\s*\(\s*0\s*\)\s*;)?\s*\n[ \t]*\*\s*\(\s*(?:s32|u32)\s*\*\s*\)\s*({IDENT})\s*=\s*([^;\n]+);\s*\n[ \t]*\*\s*\(\s*(?:u8\s*\*\*|s8\s*\*\*|void\s*\*\*|s32\s*\*|u32\s*\*)\s*\)\s*\(\s*({IDENT})\s*\+\s*4\s*\)\s*=\s*([^;\n]+);"
        ));
        let matches = finditer(&cmd_rx, clean, body_lo, body_hi);
        if matches.len() < 2 {
            continue;
        }
        let mut edits: Vec<Edit> = Vec::new();
        let mut dead_locals: BTreeSet<String> = BTreeSet::new();
        let mut ok = true;
        for m in &matches {
            let indent = to_string(group(src, m, 1));
            let temp = if m[6].is_some() {
                dead_locals.insert(to_string(group(clean, m, 2)));
                to_string(group(clean, m, 3))
            } else {
                to_string(group(clean, m, 4))
            };
            let w0_ptr = to_string(group(clean, m, 5));
            let w0_val = to_string(group(src, m, 6)).trim().to_string();
            let w1_ptr = to_string(group(clean, m, 7));
            let w1_val = to_string(group(src, m, 8)).trim().to_string();
            if w0_ptr != temp || w1_ptr != temp {
                ok = false;
                break;
            }
            dead_locals.insert(temp);
            let (ms, me) = span(m, 0);
            let repl = format!(
                "{indent}{{\n{indent}    __repair_gfx *_g = {dl}++;\n{indent}    _g->w0 = {w0_val};\n{indent}    _g->w1 = (u32)({w1_val});\n{indent}}}"
            );
            edits.push((ms, me, cs(&repl)));
        }
        if !ok {
            continue;
        }
        // Remove now-unused local pointer declarations for `p` and `temp*`.
        let mut decl_counts: BTreeMap<String, usize> = BTreeMap::new();
        for v in &dead_locals {
            // Verify `v` does not appear outside the matched blocks + its declaration.
            let esc_v: String = escape(&cs(v)).iter().collect();
            let decl_rx = re_m(&format!(r"^[ \t]*(?:u8|s8|void)\s*\*\s*{esc_v}\s*;"));
            let decls = finditer(&decl_rx, clean, body_lo, body_hi);
            if decls.len() == 1 {
                let (lds, lde) = span(&decls[0], 0);
                let ls = line_span_with_newline(src, lds, lde);
                edits.push((ls.0, ls.1, vec![]));
                decl_counts.insert(v.clone(), 1);
            }
        }
        edits.push((
            ds,
            de,
            cs(&format!("extern __repair_gfx *{dl};")),
        ));
        if !to_string(clean).contains("__repair_gfx") {
            edits.push((
                0,
                0,
                cs("typedef struct { u32 w0; u32 w1; } __repair_gfx;\n"),
            ));
        }
        let cand = edit(src, &edits);
        // Sanity: make sure no deleted local is still referenced in the edited function.
        if let Some(cpart) = view(&cand, name) {
            let still_used = decl_counts
                .keys()
                .any(|v| count_ident(&cpart.clean, cpart.opening + 1, cpart.end, v) > 0);
            if still_used {
                continue;
            }
        }
        return Some(cand);
    }

    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    seen.insert(to_string(source));

    let mut push = |cand: Vec<char>| {
        let key = to_string(&cand);
        if seen.insert(key) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Build the combined candidate first (most effective when all 2-3 patterns co-occur).
    let mut combined = source.to_vec();
    let mut steps = 0usize;

    let step_mtx = merge_split_mtxf(source, name);
    if let Some(ref c) = step_mtx {
        combined = c.clone();
        steps += 1;
    }
    let step_arr_on_comb = promote_2d_stride_array(&combined, name);
    if let Some(c) = step_arr_on_comb {
        combined = c;
        steps += 1;
    }
    let step_gfx_on_comb = rewrite_gfx_cursor_blocks(&combined, name);
    if let Some(c) = step_gfx_on_comb {
        combined = c;
        steps += 1;
    }

    if steps > 0 {
        push(combined);
    }
    if let Some(c) = step_mtx {
        push(c);
    }
    if let Some(c) = promote_2d_stride_array(source, name) {
        push(c);
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "ido_2d_struct_array_mtxf.variants" {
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

    const SAMPLE_BEST: &str = r#"s32 func_802215C8(void *, s32, s32, s32, f32, f32, f32, f32, f32, f32);
s32 func_8022A2F0();
s32 func_80231A24();
extern u16 D_8024E874;
extern char D_80253854[];
extern u8 *D_80273B90;
extern s32 D_80273BC0;
extern char D_80273BC8[];
extern char D_802743B0[];

void func_802219B8(void *arg0_in)
{
  u8 *p80273B90;
  
    s32 sp38[8];
    f32 sp48[3];
    s32 sp68[3];
    u8 *temp_v0;
    u8 *temp_v0_2;

    if (D_80273BC0 >= 0x1E) {
        func_80231A24(D_80253854);
        return;
    }
    func_8022A2F0(sp38, D_802743B0);
    func_802215C8(D_80273BC8 + (D_8024E874 * 0x3C0) + (D_80273BC0 << 5), sp68[0], sp68[1], sp68[2],
                  *(f32 *)((s8 *)arg0_in + 0x30), *(f32 *)((s8 *)arg0_in + 0x34), *(f32 *)((s8 *)arg0_in + 0x38),
                  sp48[0], sp48[1], sp48[2]);
    do {
        p80273B90 = D_80273B90;
        temp_v0 = p80273B90;
        D_80273B90 = temp_v0 + 8;
    } while (0);
    *(s32 *)temp_v0 = 0x03840010;
    *(u8 **)(temp_v0 + 4) = D_80273BC8 + (D_8024E874 * 0x3C0) + (D_80273BC0 << 5);
    p80273B90 = D_80273B90;
    temp_v0_2 = p80273B90;
    D_80273B90 = temp_v0_2 + 8;
    *(s32 *)temp_v0_2 = 0x03820010;
    *(u8 **)(temp_v0_2 + 4) = D_80273BC8 + (((D_8024E874 << 4) - D_8024E874) << 6) + (D_80273BC0 << 5) + 0x10;
    D_80273BC0 += 1;
}
"#;

    #[test]
    fn rewrites_mtxf_2d_array_and_gfx_cursor() {
        let res = variants(&cs(SAMPLE_BEST), &cs("func_802219B8"));
        assert!(!res.is_empty(), "expected at least one child");
        let combined: String = res[0].1.iter().collect();
        assert!(combined.contains("typedef union {"), "got:\n{combined}");
        assert!(combined.contains("__repair_mtxf sp38;"), "got:\n{combined}");
        assert!(combined.contains("func_8022A2F0(&sp38, D_802743B0);"), "got:\n{combined}");
        assert!(combined.contains("sp38.mf[3][0], sp38.mf[3][1], sp38.mf[3][2]"), "got:\n{combined}");
        assert!(combined.contains("sp38.mf[1][0], sp38.mf[1][1], sp38.mf[1][2]"), "got:\n{combined}");
        assert!(combined.contains("extern __repair_elem_D_80273BC8 D_80273BC8[][0x1E];"), "got:\n{combined}");
        assert!(combined.contains("&D_80273BC8[D_8024E874][D_80273BC0]"), "got:\n{combined}");
        assert!(combined.contains("&D_80273BC8[D_8024E874][D_80273BC0].sub[1]"), "got:\n{combined}");
        assert!(combined.contains("__repair_gfx *_g = D_80273B90++;"), "got:\n{combined}");
        assert!(!combined.contains("p80273B90"), "got:\n{combined}");
        assert!(!combined.contains("temp_v0"), "got:\n{combined}");
    }

    #[test]
    fn ignores_unrelated_function() {
        let src = "void f(s32 x) {\n    s32 a[4];\n    a[0] = x;\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
