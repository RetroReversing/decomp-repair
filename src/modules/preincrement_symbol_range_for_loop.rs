//! Rust-only repair: rewrite a pre-incremented pointer walk between two address-named extern
//! symbols (`p = &D_START; do/goto { p += STEP; *(T *)((char *)p - OFF) = ...; } while (p != &D_END);`)
//! into a typed struct array `extern <Tag> D_START[N];` and an indexed `for (i = 0; i < N; i++)` loop.
//!
//! Under IDO 7.1 `-O2`, a manual pointer-stride loop (`var_v1 += 213;` with negative-offset stores
//! and `var_v1 != &D_END`) keeps the exact 12 instructions but swaps the induction pointer and
//! hoisted constant registers (`$v0` <-> `$v1`, score 40). Rewriting `D_START` as a typed array of
//! `N = (END - START) / STRIDE` records and iterating with `for (i = 0; i < N; i++)` lets IDO
//! strength-reduce the loop itself and allocate the exact target registers (40 -> 0).
//!
//! Measured on an N64 game's 12-instruction record-reset routine (`ido-7.1 -O2 -mips2 -G 0
//! -non_shared -Xcpluscomm -Wab,-r4300_mul -woff 649,838,712`): both the saved best (score 40)
//! and the m2c draft went straight to 0 (byte-identical) in one child.

use std::collections::BTreeMap;

use super::integer_repair_support::{address_taken, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "preincrement_symbol_range_for_loop";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 124,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LITERAL: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const FIELD_TY: &str = r"(?:s8|u8|s16|u16|s32|u32|f32)";

fn parse_u64(text: &str) -> Option<u64> {
    let t = text.trim().trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn parse_sym_addr(sym: &str) -> Option<u64> {
    let hex = sym.strip_prefix("D_")?;
    if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u64::from_str_radix(hex, 16).ok()
}

fn type_size(ty: &str) -> Option<u64> {
    match ty {
        "s8" | "u8" | "char" | "void" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "f32" => Some(4),
        _ => None,
    }
}

fn build_record_typedef(tag: &str, fields: &BTreeMap<u64, String>, stride: u64) -> Option<String> {
    let mut lines: Vec<String> = vec![];
    let mut at = 0u64;
    for (&off, ty) in fields {
        let sz = type_size(ty)?;
        if off < at || off % sz != 0 || off + sz > stride {
            return None;
        }
        if off > at {
            lines.push(format!("    u8 pad{:X}[0x{:X}];", at, off - at));
        }
        lines.push(format!("    {} unk{:X};", ty, off));
        at = off + sz;
    }
    if stride > at {
        lines.push(format!("    u8 pad{:X}[0x{:X}];", at, stride - at));
    }
    Some(format!("typedef struct {{\n{}\n}} {};\n", lines.join("\n"), tag))
}

fn fresh_ident(source: &str, candidates: &[&str], fallback: &str) -> String {
    let chars = cs(source);
    for &cand in candidates {
        if re(&format!(r"\b{cand}\b")).search(&chars, 0).is_none() {
            return cand.to_string();
        }
    }
    fallback.to_string()
}

struct LoopMatch {
    /// Span of the entire statement sequence (from `ptr = &D_START;` through end of loop)
    /// relative to the full `source` char slice.
    full_start: usize,
    full_end: usize,
    /// Span of the loop body statements *after* `ptr += STEP;`, relative to `source`.
    body_start: usize,
    body_end: usize,
    ptr: String,
    start_sym: String,
    end_sym: String,
    step: u64,
    indent: String,
}

fn find_loop(source: &[char], body_open: usize, body_close: usize) -> Option<LoopMatch> {
    let init_re = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*&?(D_[0-9A-Fa-f]{{8}})[ \t]*;"
    ));
    let step_re = re(&format!(r"^\s*({IDENT})\s*\+=\s*({LITERAL})\s*;"));

    for init_hit in finditer(&init_re, source, body_open + 1, body_close) {
        let indent: String = group(source, &init_hit, 1).iter().collect();
        let ptr: String = group(source, &init_hit, 2).iter().collect();
        let start_sym: String = group(source, &init_hit, 3).iter().collect();
        let full_start = init_hit[0].unwrap();
        let after_init = init_hit[1].unwrap();

        // Form A: `do { ptr += STEP; ... } while (ptr != &D_END);`
        let do_re = re(r"^\s*do\s*\{");
        if let Some(do_hit) = do_re.search(&source[after_init..body_close], 0) {
            let brace = after_init + do_hit[1].unwrap() - 1;
            if let Some(after_brace) = close(source, brace, '{', '}') {
                if after_brace <= body_close {
                    let while_re = re(&format!(
                        r"^\s*while\s*\(\s*{ptr}\s*!=\s*\(?&?(D_[0-9A-Fa-f]{{8}})\)?\s*\)\s*;"
                    ));
                    if let Some(w_hit) = while_re.search(&source[after_brace..body_close], 0) {
                        let end_sym: String =
                            group(&source[after_brace..body_close], &w_hit, 1).iter().collect();
                        let full_end = after_brace + w_hit[1].unwrap();
                        let inner_start = brace + 1;
                        let inner_end = after_brace - 1;
                        if let Some(s_hit) = step_re.search(&source[inner_start..inner_end], 0) {
                            let step_ptr: String =
                                group(&source[inner_start..inner_end], &s_hit, 1).iter().collect();
                            let step_str: String =
                                group(&source[inner_start..inner_end], &s_hit, 2).iter().collect();
                            if step_ptr == ptr {
                                if let Some(step) = parse_u64(&step_str) {
                                    return Some(LoopMatch {
                                        full_start,
                                        full_end,
                                        body_start: inner_start + s_hit[1].unwrap(),
                                        body_end: inner_end,
                                        ptr,
                                        start_sym,
                                        end_sym,
                                        step,
                                        indent,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }

        // Form B: `label: { ptr += STEP; ... } if (ptr != (&D_END)) { goto label; }`
        // or without outer `{ ... }` around label body.
        let label_brace_re = re(&format!(r"^\s*({IDENT})\s*:\s*\{{"));
        if let Some(lb_hit) = label_brace_re.search(&source[after_init..body_close], 0) {
            let label: String =
                group(&source[after_init..body_close], &lb_hit, 1).iter().collect();
            let brace = after_init + lb_hit[1].unwrap() - 1;
            if let Some(after_brace) = close(source, brace, '{', '}') {
                if after_brace <= body_close {
                    let if_goto_re = re(&format!(
                        r"^\s*if\s*\(\s*{ptr}\s*!=\s*\(?\s*&?(D_[0-9A-Fa-f]{{8}})\s*\)?\s*\)\s*(?:\{{\s*goto\s+{label}\s*;\s*\}}|goto\s+{label}\s*;)"
                    ));
                    if let Some(ig_hit) = if_goto_re.search(&source[after_brace..body_close], 0) {
                        let end_sym: String =
                            group(&source[after_brace..body_close], &ig_hit, 1).iter().collect();
                        let full_end = after_brace + ig_hit[1].unwrap();
                        let inner_start = brace + 1;
                        let inner_end = after_brace - 1;
                        if let Some(s_hit) = step_re.search(&source[inner_start..inner_end], 0) {
                            let step_ptr: String =
                                group(&source[inner_start..inner_end], &s_hit, 1).iter().collect();
                            let step_str: String =
                                group(&source[inner_start..inner_end], &s_hit, 2).iter().collect();
                            if step_ptr == ptr {
                                if let Some(step) = parse_u64(&step_str) {
                                    return Some(LoopMatch {
                                        full_start,
                                        full_end,
                                        body_start: inner_start + s_hit[1].unwrap(),
                                        body_end: inner_end,
                                        ptr,
                                        start_sym,
                                        end_sym,
                                        step,
                                        indent,
                                    });
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

struct FieldAccess {
    start: usize,
    end: usize,
    ty: String,
    neg_off: u64,
}

fn find_field_accesses(body: &[char], ptr: &str) -> Vec<FieldAccess> {
    let mut hits: Vec<FieldAccess> = vec![];

    // M2C_FIELD(ptr, T *, -OFF)
    let m2c_re = re(&format!(
        r"M2C_FIELD\(\s*{ptr}\s*,\s*({FIELD_TY})\s*\*\s*,\s*-\s*({LITERAL})\s*\)"
    ));
    for m in finditer(&m2c_re, body, 0, body.len()) {
        let (s, e) = span(&m, 0);
        let ty: String = group(body, &m, 1).iter().collect();
        let off_str: String = group(body, &m, 2).iter().collect();
        if let Some(neg_off) = parse_u64(&off_str) {
            hits.push(FieldAccess { start: s, end: e, ty, neg_off });
        }
    }

    // *((T *)(((char *) ptr) + (-OFF))) or *((T *)((s8 *)ptr - OFF))
    let deref_re = re(&format!(
        r"\*\s*\(\s*\(\s*({FIELD_TY})\s*\*\s*\)\s*\(\s*\(?\s*\(\s*(?:char|s8|u8)\s*\*\s*\)\s*{ptr}\s*\)?\s*(?:\+\s*\(\s*-\s*({LITERAL})\s*\)|-\s*({LITERAL}))\s*\)\s*\)"
    ));
    for m in finditer(&deref_re, body, 0, body.len()) {
        let (s, e) = span(&m, 0);
        if hits.iter().any(|h| s < h.end && e > h.start) {
            continue;
        }
        let ty: String = group(body, &m, 1).iter().collect();
        let off_str: String = if m[4].is_some() {
            group(body, &m, 2).iter().collect()
        } else {
            group(body, &m, 3).iter().collect()
        };
        if let Some(neg_off) = parse_u64(&off_str) {
            hits.push(FieldAccess { start: s, end: e, ty, neg_off });
        }
    }

    hits.sort_by_key(|h| h.start);
    hits
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fn_inner = &clean[part.opening + 1..part.end.saturating_sub(1)];

    let Some(lp) = find_loop(clean, part.opening, part.end.saturating_sub(1)) else {
        return vec![];
    };

    if address_taken(fn_inner, &cs(&lp.ptr)) {
        return vec![];
    }

    // Find declaration of `ptr` inside the function body.
    let decl_re = re_m(&format!(
        r"^([ \t]*)(s8|u8|s16|u16|s32|u32|f32|char|void|M2C_UNK)\s*\*\s*{}\s*;\s*$",
        lp.ptr
    ));
    let Some(decl_hit) = decl_re.search(fn_inner, 0) else {
        return vec![];
    };
    let decl_indent: String = group(fn_inner, &decl_hit, 1).iter().collect();
    let ptr_elem_ty: String = group(fn_inner, &decl_hit, 2).iter().collect();
    let decl_start = part.opening + 1 + decl_hit[0].unwrap();
    let decl_end = part.opening + 1 + decl_hit[1].unwrap();

    // Parse start and end symbol addresses.
    let (Some(start_addr), Some(end_addr)) =
        (parse_sym_addr(&lp.start_sym), parse_sym_addr(&lp.end_sym))
    else {
        return vec![];
    };
    if end_addr <= start_addr || lp.step == 0 {
        return vec![];
    }
    let span_bytes = end_addr - start_addr;

    // Resolve byte stride from pointer element type and step.
    let stride_bytes = if ptr_elem_ty == "M2C_UNK" {
        // m2c often prints byte stride directly on M2C_UNK * (even though M2C_UNK is typedef s32).
        if span_bytes % lp.step == 0 {
            lp.step
        } else if span_bytes % (lp.step * 4) == 0 {
            lp.step * 4
        } else {
            return vec![];
        }
    } else {
        let Some(elem_sz) = type_size(&ptr_elem_ty) else { return vec![] };
        let sb = lp.step.checked_mul(elem_sz).unwrap_or(0);
        if sb == 0 || span_bytes % sb != 0 {
            return vec![];
        }
        sb
    };

    let count = span_bytes / stride_bytes;
    if !(2..=4096).contains(&count) {
        return vec![];
    }

    // Find all negative-offset field accesses inside the loop body.
    let body_slice = &clean[lp.body_start..lp.body_end];
    let accesses = find_field_accesses(body_slice, &lp.ptr);
    if accesses.is_empty() {
        return vec![];
    }

    // Ensure every occurrence of `ptr` in the function is accounted for:
    // 1 decl + 1 init + 1 step + accesses.len() + 1 loop condition = accesses.len() + 4.
    let total_ptr_uses = re(&format!(r"\b{}\b", lp.ptr)).find_all(fn_inner).len();
    if total_ptr_uses != accesses.len() + 4 {
        return vec![];
    }

    // Collect struct fields from negative offsets (`real_off = stride_bytes - neg_off`).
    let mut fields: BTreeMap<u64, String> = BTreeMap::new();
    for acc in &accesses {
        if acc.neg_off == 0 || acc.neg_off > stride_bytes {
            return vec![];
        }
        let real_off = stride_bytes - acc.neg_off;
        match fields.get(&real_off) {
            Some(existing) if existing != &acc.ty => return vec![],
            Some(_) => {}
            None => {
                fields.insert(real_off, acc.ty.clone());
            }
        }
    }

    let source_str: String = source.iter().collect();
    let tag = format!("{}_rec", lp.start_sym);
    if re(&format!(r"\b{tag}\b")).search(clean, 0).is_some() {
        return vec![];
    }
    let Some(rec_typedef) = build_record_typedef(&tag, &fields, stride_bytes) else {
        return vec![];
    };

    // Find extern declaration for start_sym (and optionally end_sym) before the function.
    let start_ext_re = re_m(&format!(
        r"^[ \t]*extern\s+[A-Za-z0-9_ \t]+?\b{}\b(?:\s*\[\s*\d*\s*\])?\s*;\s*$",
        lp.start_sym
    ));
    let Some(start_ext_hit) = start_ext_re.search(&clean[..part.opening], 0) else {
        return vec![];
    };
    let start_ext_span = span(&start_ext_hit, 0);

    let end_ext_re = re_m(&format!(
        r"^[ \t]*extern\s+[A-Za-z0-9_ \t]+?\b{}\b(?:\s*\[\s*\d*\s*\])?\s*;\s*\n?",
        lp.end_sym
    ));
    let end_ext_span = end_ext_re
        .search(&clean[..part.opening], 0)
        .filter(|_| re(&format!(r"\b{}\b", lp.end_sym)).find_all(fn_inner).len() == 1)
        .map(|h| span(&h, 0));

    let counter = fresh_ident(&source_str, &["i", "idx", "k", "__idx"], "__rec_i");

    // Rewrite loop body accesses to `D_START[i].unk<REAL_OFF>`.
    let mut new_loop_body = String::new();
    let mut pos = 0usize;
    for acc in &accesses {
        new_loop_body.extend(&body_slice[pos..acc.start]);
        let real_off = stride_bytes - acc.neg_off;
        new_loop_body.push_str(&format!("{}[{}].unk{:X}", lp.start_sym, counter, real_off));
        pos = acc.end;
    }
    new_loop_body.extend(&body_slice[pos..]);
    let trimmed_body = new_loop_body.trim();
    let body_lines: String = trimmed_body
        .lines()
        .map(|line| format!("{}    {}\n", lp.indent, line.trim()))
        .collect();

    let new_loop = format!(
        "{indent}for ({ctr} = 0; {ctr} < {count}; {ctr}++) {{\n{body_lines}{indent}}}",
        indent = lp.indent,
        ctr = counter,
        count = count,
        body_lines = body_lines,
    );

    let new_decl = format!("{decl_indent}s32 {counter};");
    let new_start_ext = format!("{rec_typedef}extern {tag} {}[{count}];", lp.start_sym);

    let mut edits: Vec<(usize, usize, String)> = vec![
        (start_ext_span.0, start_ext_span.1, new_start_ext),
        (decl_start, decl_end, new_decl),
        (lp.full_start, lp.full_end, new_loop),
    ];
    if let Some((es, ee)) = end_ext_span {
        edits.push((es, ee, String::new()));
    }
    edits.sort_by_key(|e| e.0);
    // Reject overlapping edits.
    for w in edits.windows(2) {
        if w[1].0 < w[0].1 {
            return vec![];
        }
    }

    let mut out = String::with_capacity(source.len() + 128);
    let mut cur = 0usize;
    for (s, e, rep) in edits {
        out.extend(&source[cur..s]);
        out.push_str(&rep);
        cur = e;
    }
    out.extend(&source[cur..]);

    vec![(cs(FAMILY), cs(&out))]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "preincrement_symbol_range_for_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAVED_BEST_SRC: &str = "\
extern s32 D_803482A0;
extern s32 D_80348948;
void func_803048F0(void)
{
  s32 *var_v1;
 var_v1 = &D_803482A0; __repair_rows: { var_v1 += 213;
    *((s8 *) (((char *) var_v1) + (-8))) = 0;
    *((s32 *) (((char *) var_v1) + (-4))) = 1;
    *((s32 *) (((char *) var_v1) + (-0xC))) = 0;
  }

  if (var_v1 != (&D_80348948))
  {
    goto __repair_rows;
  }
}
";

    const DRAFT_SRC: &str = "\
extern M2C_UNK D_803482A0;
extern M2C_UNK D_80348948;

void func_803048F0(void) {
    M2C_UNK *var_v1;

    var_v1 = &D_803482A0;
    do {
        var_v1 += 0x354;
        M2C_FIELD(var_v1, s8 *, -8) = 0;
        M2C_FIELD(var_v1, s32 *, -4) = 1;
        M2C_FIELD(var_v1, s32 *, -0xC) = 0;
    } while (var_v1 != &D_80348948);
}
";

    #[test]
    fn rewrites_saved_best_goto_form() {
        let v = variants(&cs(SAVED_BEST_SRC), &cs("func_803048F0"));
        assert_eq!(v.len(), 1);
        let text: String = v[0].1.iter().collect();
        assert!(text.contains("typedef struct {"), "missing struct: {text}");
        assert!(text.contains("u8 pad0[0x348];"), "missing pad: {text}");
        assert!(text.contains("s32 unk348;"), "missing unk348: {text}");
        assert!(text.contains("s8 unk34C;"), "missing unk34C: {text}");
        assert!(text.contains("u8 pad34D[0x3];"), "missing align pad: {text}");
        assert!(text.contains("s32 unk350;"), "missing unk350: {text}");
        assert!(text.contains("extern D_803482A0_rec D_803482A0[2];"), "missing extern array: {text}");
        assert!(!text.contains("D_80348948"), "stale end symbol: {text}");
        assert!(text.contains("s32 i;"), "missing counter: {text}");
        assert!(text.contains("for (i = 0; i < 2; i++) {"), "missing for loop: {text}");
        assert!(text.contains("D_803482A0[i].unk34C = 0;"), "missing unk34C store: {text}");
        assert!(text.contains("D_803482A0[i].unk350 = 1;"), "missing unk350 store: {text}");
        assert!(text.contains("D_803482A0[i].unk348 = 0;"), "missing unk348 store: {text}");
        assert!(!text.contains("var_v1"), "var_v1 still present: {text}");
        assert!(!text.contains("__repair_rows"), "label still present: {text}");
    }

    #[test]
    fn rewrites_m2c_draft_do_while_form() {
        let v = variants(&cs(DRAFT_SRC), &cs("func_803048F0"));
        assert_eq!(v.len(), 1);
        let text: String = v[0].1.iter().collect();
        assert!(text.contains("extern D_803482A0_rec D_803482A0[2];"), "missing extern array: {text}");
        assert!(text.contains("for (i = 0; i < 2; i++) {"), "missing for loop: {text}");
        assert!(text.contains("D_803482A0[i].unk34C = 0;"), "missing unk34C store: {text}");
        assert!(text.contains("D_803482A0[i].unk350 = 1;"), "missing unk350 store: {text}");
        assert!(text.contains("D_803482A0[i].unk348 = 0;"), "missing unk348 store: {text}");
    }

    #[test]
    fn declines_when_range_not_divisible_by_stride() {
        let bad = DRAFT_SRC.replace("D_80348948", "D_8034894C");
        assert!(variants(&cs(&bad), &cs("func_803048F0")).is_empty());
    }

    #[test]
    fn declines_when_pointer_escapes() {
        let bad = DRAFT_SRC.replace(
            "} while (var_v1 != &D_80348948);",
            "} while (var_v1 != &D_80348948);\n    func_other(var_v1);",
        );
        assert!(variants(&cs(&bad), &cs("func_803048F0")).is_empty());
    }
}
