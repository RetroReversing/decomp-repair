//! Rust-only repair: collapse a pair of adjacent 32-bit word call arguments loaded from an
//! 8-byte-strided `extern char[]` / `extern u8[]` array into a single 64-bit `f64` (or `u64`)
//! element `sym[idx]`, removing the intermediate byte-pointer local.
//!
//! Under MIPS O32 varargs (e.g. `printf("%f", arr[idx])`), IDO 7.1 passes a 64-bit `double`
//! (`f64`) in `$a2/$a3` via `sll $t6, idx, 3; addu $t7, base, $t6; lw $a2, 0($t7); lw $a3, 4($t7)`.
//! m2c decompiles this as a byte-pointer local `ptr = sym + (idx * 8)` followed by two 32-bit
//! word arguments `*(s32 *)((char *)ptr + 0), *(s32 *)((char *)ptr + 4)`. Because `ptr` is a
//! declared local, IDO's `uopt` allocates it to `$v0` instead of `ugen`'s `$t7` (score 15 on
//! `aero-fighters-assaul` `func_8022D3F0`). Retyping `sym` to `f64[]`, passing `sym[idx]`
//! directly without the pointer local, and (when present) collapsing a companion `do-while`
//! modulo cursor closes `func_8022D3F0` from score 15 to 0.
use std::collections::HashSet;

use super::aero_text::{match_close, split_top, text, trim_span};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "f64_word_pair_call_arg",
    families: &["f64_word_pair_call_arg"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "f64_word_pair_call_arg";
const MAX_CHILDREN: usize = 8;

struct StridePtr {
    ptr_name: String,
    sym_name: String,
    idx_expr: String,
    assign_span: (usize, usize),
    decl_span: Option<(usize, usize)>,
}

fn find_stride_ptrs(clean: &[char], body_start: usize, body_end: usize) -> Vec<StridePtr> {
    let assign_re = re(
        r"\b([A-Za-z_]\w*)\s*=\s*(?:\(\s*(?:void|char|u8|s8)\s*\*\s*\)\s*)?([A-Za-z_]\w*)\s*\+\s*\(?\s*([A-Za-z_]\w*)\s*(?:\*\s*8|<<\s*3)\s*\)?\s*;",
    );
    let mut out = vec![];
    for m in finditer(&assign_re, clean, body_start, body_end) {
        let ptr_name = text(clean, m[2].unwrap(), m[3].unwrap());
        let sym_name = text(clean, m[4].unwrap(), m[5].unwrap());
        let idx_expr = text(clean, m[6].unwrap(), m[7].unwrap());
        let assign_span = (m[0].unwrap(), m[1].unwrap());
        let decl_re = re(&format!(
            r"(?m)[ \t]*(?:void|char|u8|s8|unsigned\s+char|signed\s+char)\s*\*\s*{ptr_name}\s*;\r?\n?"
        ));
        let decl_span = finditer(&decl_re, clean, body_start, body_end)
            .into_iter()
            .next()
            .map(|d| (d[0].unwrap(), d[1].unwrap()));
        out.push(StridePtr {
            ptr_name,
            sym_name,
            idx_expr,
            assign_span,
            decl_span,
        });
    }
    out
}

fn strip_parens(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            break;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + ch.len_utf8() < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps {
            t = t[1..t.len() - 1].trim();
        } else {
            break;
        }
    }
    t
}

/// Returns `Some(offset)` (`0` or `4`) if `arg` is a 32-bit word load from `ptr + offset`.
fn word_load_offset(arg: &str, ptr: &str) -> Option<u32> {
    let s = strip_parens(arg);
    // Pattern 1: M2C_FIELD(ptr, s32 *, 0) or M2C_FIELD(ptr, u32 *, 4)
    let m2c_re = re(&format!(
        r"^M2C_FIELD\(\s*{ptr}\s*,\s*(?:s32|u32|int|unsigned\s+int|M2C_UNK32|M2C_UNK)\s*\*\s*,\s*(0|4|0x0|0x4)\s*\)$"
    ));
    let sc = cs(s);
    if let Some(m) = finditer(&m2c_re, &sc, 0, sc.len()).into_iter().next() {
        let off = text(&sc, m[2].unwrap(), m[3].unwrap());
        return Some(if off.ends_with('4') { 4 } else { 0 });
    }
    // Pattern 2: *((s32 *)(((char *) ptr) + 0)) / *(s32 *)((u8 *)ptr + 4) / *(s32 *)ptr
    if let Some(rest) = s.strip_prefix('*') {
        let inner = strip_parens(rest);
        let cast_re = re(r"^\(\s*(?:s32|u32|int|unsigned\s+int|M2C_UNK32|M2C_UNK)\s*\*\s*\)\s*(.+)$");
        let ic = cs(inner);
        if let Some(m) = finditer(&cast_re, &ic, 0, ic.len()).into_iter().next() {
            let addr_raw = text(&ic, m[2].unwrap(), m[3].unwrap());
            let addr = strip_parens(&addr_raw);
            let bare_ptr_re = re(&format!(
                r"^(?:\(\s*(?:char|s8|u8|void)\s*\*\s*\)\s*)?{ptr}$"
            ));
            let ac = cs(addr);
            if !finditer(&bare_ptr_re, &ac, 0, ac.len()).is_empty() {
                return Some(0);
            }
            let plus_re = re(&format!(
                r"^\(?[ \t]*(?:\(\s*(?:char|s8|u8|void)\s*\*\s*\)\s*)?{ptr}[ \t]*\)?\s*\+\s*(0|4|0x0|0x4)$"
            ));
            if let Some(pm) = finditer(&plus_re, &ac, 0, ac.len()).into_iter().next() {
                let off = text(&ac, pm[2].unwrap(), pm[3].unwrap());
                return Some(if off.ends_with('4') { 4 } else { 0 });
            }
        }
    }
    None
}

fn find_extern_byte_array(clean: &[char], before: usize, sym: &str) -> Option<(usize, usize)> {
    let decl_re = re(&format!(
        r"\bextern\s+(?:char|u8|s8|unsigned\s+char|signed\s+char)\s+{sym}\s*\[\s*\]\s*;"
    ));
    finditer(&decl_re, clean, 0, before)
        .into_iter()
        .next()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
}

fn find_kr_callee_decl(clean: &[char], before: usize, callee: &str) -> Option<(usize, usize)> {
    let decl_re = re(&format!(
        r"(?m)^[ \t]*(?:extern\s+)?(?:s32|u32|int|void|M2C_UNK)\s+{callee}\s*\(\s*\)\s*;"
    ));
    finditer(&decl_re, clean, 0, before)
        .into_iter()
        .next()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
}

/// Optional companion rewrite: collapse
///   `i = 0; cursor = start + 1; do { idx = cursor % N; <body...> i += 1; cursor += 1; } while (i != N);`
/// into
///   `for (i = 0; i < N; i++) { idx = (start + 1 + i) % N; <body...> }`
/// when `cursor` has no other uses, and normalize `unsigned long start;` to `s32 start;`.
fn fold_companion_do_while(src: &str, idx_name: &str) -> Option<String> {
    let sc = cs(src);
    let pat = re(&format!(
        r"\b([A-Za-z_]\w*)\s*=\s*0\s*;\s*([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*\+\s*1\s*;\s*do\s*\{{\s*{idx_name}\s*=\s*([A-Za-z_]\w*)\s*%\s*(\d+)\s*;"
    ));
    let m = finditer(&pat, &sc, 0, sc.len()).into_iter().next()?;
    let i_var = text(&sc, m[2].unwrap(), m[3].unwrap());
    let cur_var = text(&sc, m[4].unwrap(), m[5].unwrap());
    let start_var = text(&sc, m[6].unwrap(), m[7].unwrap());
    let cur_mod = text(&sc, m[8].unwrap(), m[9].unwrap());
    let bound = text(&sc, m[10].unwrap(), m[11].unwrap());
    if cur_var != cur_mod {
        return None;
    }

    // Find the matching closing brace of `do { ... }`
    let do_pos = src[m[0].unwrap()..m[1].unwrap()].find("do")?;
    let brace_open = m[0].unwrap() + do_pos + src[m[0].unwrap() + do_pos..].find('{')?;
    let brace_close = match_close(&sc, brace_open)?;

    let after_brace = &src[brace_close + 1..];
    let while_re = re(&format!(r"^\s*while\s*\(\s*{i_var}\s*!=\s*{bound}\s*\)\s*;"));
    let ac = cs(after_brace);
    let wm = finditer(&while_re, &ac, 0, ac.len()).into_iter().next()?;
    let loop_end = brace_close + 1 + wm[1].unwrap();

    // Inner body after `idx = cursor % N;` up to `i += 1; cursor += 1;`
    let inner_body = &src[m[1].unwrap()..brace_close];
    let tail_re = re(&format!(
        r"\s*{i_var}\s*\+=\s*1\s*;\s*{cur_var}\s*\+=\s*1\s*;\s*$"
    ));
    let ic = cs(inner_body);
    let tm = finditer(&tail_re, &ic, 0, ic.len()).into_iter().next()?;
    let kept_body = &inner_body[..tm[0].unwrap()];

    // Ensure `cur_var` does not appear anywhere else in `kept_body`.
    let cur_re = re(&format!(r"\b{cur_var}\b"));
    let kc = cs(kept_body);
    if !finditer(&cur_re, &kc, 0, kc.len()).is_empty() {
        return None;
    }

    let replacement = format!(
        "for ({i_var} = 0; {i_var} < {bound}; {i_var}++) {{\n    {idx_name} = ({start_var} + 1 + {i_var}) % {bound};{kept_body}\n  }}"
    );
    let mut out = format!("{}{}{}", &src[..m[0].unwrap()], replacement, &src[loop_end..]);

    // Remove dead `s32 cur_var;` declaration if cur_var is no longer used anywhere else.
    let decl_re = re(&format!(r"(?m)[ \t]*(?:s32|u32|int)\s+{cur_var}\s*;\r?\n?"));
    let oc = cs(&out);
    if let Some(dm) = finditer(&decl_re, &oc, 0, oc.len()).into_iter().next() {
        let without_decl = format!("{}{}", &out[..dm[0].unwrap()], &out[dm[1].unwrap()..]);
        let wc = cs(&without_decl);
        if finditer(&cur_re, &wc, 0, wc.len()).is_empty() {
            out = without_decl;
        }
    }

    // Normalize `unsigned long start_var;` -> `s32 start_var;`
    let ul_re = re(&format!(r"\bunsigned\s+long\s+{start_var}\s*;"));
    let oc2 = cs(&out);
    if let Some(um) = finditer(&ul_re, &oc2, 0, oc2.len()).into_iter().next() {
        out = format!(
            "{}s32 {start_var};{}",
            &out[..um[0].unwrap()],
            &out[um[1].unwrap()..]
        );
    }

    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());

    let ptrs = find_stride_ptrs(clean, part.opening, part.end);
    if ptrs.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for sp in &ptrs {
        let Some(ext_span) = find_extern_byte_array(clean, part.opening, &sp.sym_name) else {
            continue;
        };

        // Count total occurrences of `ptr_name` in the function body:
        // must be 1 (decl) + 1 (assign) + 2 (the paired word-load args) = 3 or 4 total.
        let ptr_re = re(&format!(r"\b{}\b", sp.ptr_name));
        let total_ptr_refs = finditer(&ptr_re, clean, part.opening, part.end).len();
        let expected_refs = if sp.decl_span.is_some() { 4 } else { 3 };
        if total_ptr_refs != expected_refs {
            continue;
        }

        // Find a call with consecutive (offset 0, offset 4) word loads from `sp.ptr_name`.
        for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), clean, part.opening, part.end) {
            let callee = text(clean, m[2].unwrap(), m[3].unwrap());
            if callee == fname
                || callee.starts_with("M2C_")
                || matches!(
                    callee.as_str(),
                    "if" | "while" | "switch" | "for" | "return" | "sizeof"
                )
            {
                continue;
            }
            let open = m[1].unwrap() - 1;
            let Some(close) = match_close(clean, open) else {
                continue;
            };
            let args = split_top(clean, open + 1, close, ",");
            if args.len() < 2 {
                continue;
            }

            let mut pair_idx = None;
            for k in 0..args.len() - 1 {
                let (a0, b0) = trim_span(clean, args[k].0, args[k].1);
                let (a1, b1) = trim_span(clean, args[k + 1].0, args[k + 1].1);
                let s0 = text(clean, a0, b0);
                let s1 = text(clean, a1, b1);
                if word_load_offset(&s0, &sp.ptr_name) == Some(0)
                    && word_load_offset(&s1, &sp.ptr_name) == Some(4)
                {
                    pair_idx = Some((a0, b1));
                    break;
                }
            }
            let Some((pair_start, pair_end)) = pair_idx else {
                continue;
            };

            let kr_decl = find_kr_callee_decl(clean, part.opening, &callee);

            for elem_ty in ["f64", "u64"] {
                let mut base_edits = vec![
                    (
                        ext_span.0,
                        ext_span.1,
                        cs(&format!("extern {elem_ty} {}[];", sp.sym_name)),
                    ),
                    (sp.assign_span.0, sp.assign_span.1, vec![]),
                    (
                        pair_start,
                        pair_end,
                        cs(&format!("{}[{}]", sp.sym_name, sp.idx_expr)),
                    ),
                ];
                if let Some(dspan) = sp.decl_span {
                    base_edits.push((dspan.0, dspan.1, vec![]));
                }

                // Variant A: upgrade K&R callee to varargs (if present) + fold companion do-while
                if let Some(kspan) = kr_decl {
                    let mut v_edits = base_edits.clone();
                    v_edits.push((
                        kspan.0,
                        kspan.1,
                        cs(&format!("void {callee}(const char *, ...);")),
                    ));
                    let cand = edit(source, &v_edits);
                    let cand_str: String = cand.iter().collect();
                    if let Some(folded) = fold_companion_do_while(&cand_str, &sp.idx_expr) {
                        let fc = cs(&folded);
                        if seen.insert(fc.clone()) {
                            out.push((cs(FAMILY), fc));
                        }
                    }
                    if seen.insert(cand.clone()) {
                        out.push((cs(FAMILY), cand));
                    }
                }

                // Variant B: plain retype without changing callee prototype
                let cand = edit(source, &base_edits);
                let cand_str: String = cand.iter().collect();
                if let Some(folded) = fold_companion_do_while(&cand_str, &sp.idx_expr) {
                    let fc = cs(&folded);
                    if seen.insert(fc.clone()) {
                        out.push((cs(FAMILY), fc));
                    }
                }
                if seen.insert(cand.clone()) {
                    out.push((cs(FAMILY), cand));
                }

                if out.len() >= MAX_CHILDREN {
                    return out;
                }
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "f64_word_pair_call_arg.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapses_func_8022d3f0_word_pair_to_f64_array_and_for_loop() {
        let src = "\
s32 func_8022D04C();
s32 func_80231A24();
extern char sUvScRspLogRingFmt[];
extern char sUvScRspLogRingHeaderFmt[];
extern char sUvScRspLogRingsInvalidFmt[];
extern char gRspLogTimestamps[];
extern s32 gRspLogIndex;
extern s32 gRspLogRingValid;
void func_8022D3F0(void)
{
  s32 var_s1;
  s32 temp_hi;
  unsigned long sp34;
  s32 var_s2;
  void *temp_t7;
  sp34 = gRspLogIndex;
 func_80231A24(sUvScRspLogRingFmt, gRspLogIndex); var_s1 = 0; var_s2 = sp34 + 1; do { temp_hi = var_s2 % 5; temp_t7 = gRspLogTimestamps + (temp_hi * 8);
    func_80231A24(sUvScRspLogRingHeaderFmt, temp_hi, *((s32 *) (((char *) temp_t7) + 0)), *((s32 *) (((char *) temp_t7) + 4)));
    func_8022D04C(temp_hi);
    var_s1 += 1;
    var_s2 += 1;
  }
  while (var_s1 != 5);
  gRspLogRingValid = 0;
  func_80231A24(sUvScRspLogRingsInvalidFmt, sp34, gRspLogIndex);
}
";
        let res = variants(&cs(src), &cs("func_8022D3F0"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("extern f64 gRspLogTimestamps[];")
                && first.contains("void func_80231A24(const char *, ...);")
                && first.contains("func_80231A24(sUvScRspLogRingHeaderFmt, temp_hi, gRspLogTimestamps[temp_hi]);")
                && first.contains("for (var_s1 = 0; var_s1 < 5; var_s1++)")
                && first.contains("temp_hi = (sp34 + 1 + var_s1) % 5;")
                && first.contains("s32 sp34;")
                && !first.contains("temp_t7")
                && !first.contains("var_s2"),
            "{first}"
        );
    }

    #[test]
    fn handles_m2c_field_word_pair_without_loop() {
        let src = "\
s32 log_fn();
extern u8 gTimes[];
void f(s32 idx) {
    char *p;
    p = gTimes + (idx << 3);
    log_fn(\"%f\", M2C_FIELD(p, s32 *, 0), M2C_FIELD(p, s32 *, 4));
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(
            first.contains("extern f64 gTimes[];")
                && first.contains("log_fn(\"%f\", gTimes[idx]);")
                && !first.contains("char *p;"),
            "{first}"
        );
    }

    #[test]
    fn skips_when_pointer_has_extra_use() {
        let src = "\
s32 log_fn();
extern char gTimes[];
void f(s32 idx) {
    void *p;
    p = gTimes + (idx * 8);
    log_fn(p, *(s32 *)((char *)p + 0), *(s32 *)((char *)p + 4));
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }

    #[test]
    fn the_registry_reaches_it() {
        // It was declared for weeks without a `dispatch`, so every caller got "no answer" and no child was ever judged.
        assert!(dispatch("f64_word_pair_call_arg.variants", &["u:void f(void) {}", "u:f"]).is_some());
    }
}
