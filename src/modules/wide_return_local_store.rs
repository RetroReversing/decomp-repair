//! Rust-only repair: widen a narrowed 32-bit local that receives a 64-bit callee return back to
//! `u64`/`s64`, drop split high/low-word alias locals (and any `ret = 0;` clobber scaffolding),
//! and collapse adjacent `+0`/`+4` 32-bit stores of the split halves into a single 64-bit store.
//!
//! When m2c or an earlier repair narrows a `u64`/`s64` callee return into a `u32`/`s32` local
//! (`temp_ret = callee(...);`) and splits its halves into alias locals (`temp_v0`, `temp_v1`)
//! stored at `+0` and `+4` of the same pointer, IDO 7.1 `-O2 -mips2` cannot emit the target's
//! `$v0` (high word) / `$v1` (low word) register layout from 32-bit locals or manual `>> 32`
//! shifts (which spill into `$s0-$s2` and grow the stack frame). Keeping the return value in a
//! single `u64`/`s64` local and writing `*((u64 *) ptr) = temp_ret;` (with `(u8)`/`(u16)`/`(u32)`
//! narrowing casts for smaller arms) keeps `$v0:$v1` live across a `switch` and closes
//! `aero-fighters-assaul` `func_80225424` from score 15 to 0 in one step.
use std::collections::{HashMap, HashSet};

use super::aero_text::text;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, re_m};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "wide_return_local_store",
    families: &["wide_return_local_store"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "wide_return_local_store";
const MAX_CHILDREN: usize = 8;

/// Collect `callee -> wide_return_type` for 64-bit integer prototypes preceding the function.
fn wide_prototypes(clean: &[char], before: usize, self_name: &str) -> Vec<(String, String)> {
    let proto_re = re_m(
        r"^[ \t]*(?:extern[ \t]+)?(unsigned[ \t]+long[ \t]+long|signed[ \t]+long[ \t]+long|long[ \t]+long|u64|s64)[ \t]+([A-Za-z_]\w*)[ \t]*\([^;{}]*\)[ \t]*;",
    );
    let mut out = vec![];
    for m in finditer(&proto_re, clean, 0, before) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        let callee = text(clean, m[4].unwrap(), m[5].unwrap());
        if callee != self_name {
            let norm_ty = if ty.starts_with("u64") || ty.starts_with("unsigned") {
                "u64".to_string()
            } else {
                "s64".to_string()
            };
            if !out.iter().any(|(c, _)| c == &callee) {
                out.push((callee, norm_ty));
            }
        }
    }
    out
}

/// Find a simple single-variable 32-bit integer local declaration inside `open..end`.
/// Returns `(stmt_start, stmt_end, type_start, type_end, is_signed)`.
fn find_32bit_local_decl(
    clean: &[char],
    open: usize,
    end: usize,
    var: &str,
) -> Option<(usize, usize, usize, usize, bool)> {
    let decl_re = re_m(&format!(
        r"^[ \t]*(unsigned[ \t]+int|signed[ \t]+int|u32|s32|int)[ \t]+{var}[ \t]*;[ \t]*\r?\n?"
    ));
    let hits = finditer(&decl_re, clean, open, end);
    if hits.len() != 1 {
        return None;
    }
    let h = &hits[0];
    let ty = text(clean, h[2].unwrap(), h[3].unwrap());
    let is_signed = ty == "s32" || ty == "int" || ty.starts_with("signed");
    Some((
        h[0].unwrap(),
        h[1].unwrap(),
        h[2].unwrap(),
        h[3].unwrap(),
        is_signed,
    ))
}

/// Check if an expression is a cast/parenthesized wrapper around a single variable in `family_vars`.
fn unwrap_family_var<'a>(expr: &str, family_vars: &'a HashSet<String>) -> Option<&'a str> {
    let mut s = expr.trim();
    loop {
        // Strip outer matching parentheses.
        if s.starts_with('(') && s.ends_with(')') {
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (idx, ch) in s.char_indices() {
                match ch {
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth == 0 && idx + 1 < s.len() {
                            wraps_all = false;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if wraps_all {
                s = s[1..s.len() - 1].trim();
                continue;
            }
        }
        // Strip leading C scalar cast `(u32)`, `(s32)`, `(u64)`, `(s64)`, `(unsigned int)`, etc.
        if s.starts_with('(') {
            if let Some(close) = s.find(')') {
                let inner = s[1..close].trim();
                let is_scalar_cast = !inner.is_empty()
                    && inner
                        .split_whitespace()
                        .all(|w| matches!(w, "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "u64" | "s64" | "unsigned" | "signed" | "int" | "long" | "short" | "char"));
                if is_scalar_cast {
                    s = s[close + 1..].trim();
                    continue;
                }
            }
        }
        break;
    }
    // Also allow `(var >> 32)` or `var >> 32`.
    if let Some((lhs, rhs)) = s.split_once(">>") {
        if rhs.trim() == "32" {
            let lhs = lhs.trim().trim_matches(|c| c == '(' || c == ')').trim();
            if let Some(v) = family_vars.get(lhs) {
                return Some(v.as_str());
            }
        }
    }
    family_vars.get(s).map(|v| v.as_str())
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let fname = text(name, 0, name.len());
    let protos = wide_prototypes(clean, part.opening, &fname);
    if protos.is_empty() {
        return vec![];
    }

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for (callee, wide_ty) in protos {
        let call_assign_re = re(&format!(
            r"\b([A-Za-z_]\w*)[ \t]*=[ \t]*(?:\([^()]*\)[ \t]*)?{callee}[ \t]*\("
        ));
        for cm in finditer(&call_assign_re, clean, part.opening, part.end) {
            let ret_var = text(clean, cm[2].unwrap(), cm[3].unwrap());
            let Some((_, _, ret_ty_a, ret_ty_b, _)) =
                find_32bit_local_decl(clean, part.opening, part.end, &ret_var)
            else {
                continue;
            };

            // Find single-assignment alias locals copied from `ret_var` (and optional `ret_var = 0;`).
            let mut family_vars: HashSet<String> = HashSet::new();
            family_vars.insert(ret_var.clone());

            let mut alias_info: HashMap<String, (usize, usize, bool, Vec<(usize, usize)>)> =
                HashMap::new();
            let assign_re = re(&format!(
                r"([ \t]*)([A-Za-z_]\w*)[ \t]*=[ \t]*([^;{{}}\n]+);([ \t]*(?:{ret_var}[ \t]*=[ \t]*0[uUlL]*[ \t]*;)?)([ \t]*\r?\n?)"
            ));
            let mut zero_clobber_spans: Vec<(usize, usize)> = vec![];

            // Standalone `ret_var = 0;` lines.
            let standalone_zero_re =
                re_m(&format!(r"^[ \t]*{ret_var}[ \t]*=[ \t]*0[uUlL]*[ \t]*;[ \t]*\r?\n?"));
            for zm in finditer(&standalone_zero_re, clean, part.opening, part.end) {
                zero_clobber_spans.push((zm[0].unwrap(), zm[1].unwrap()));
            }

            for am in finditer(&assign_re, clean, part.opening, part.end) {
                let lhs = text(clean, am[4].unwrap(), am[5].unwrap());
                let rhs = text(clean, am[6].unwrap(), am[7].unwrap());
                if lhs == ret_var {
                    continue;
                }
                if unwrap_family_var(&rhs, &family_vars).is_none() {
                    continue;
                }
                let Some((decl_a, decl_b, _, _, is_signed)) =
                    find_32bit_local_decl(clean, part.opening, part.end, &lhs)
                else {
                    continue;
                };
                // Ensure `lhs` is only assigned once in the function body.
                let lhs_assign_re = re(&format!(r"\b{lhs}[ \t]*=(?!=)"));
                if finditer(&lhs_assign_re, clean, part.opening, part.end).len() != 1 {
                    continue;
                }
                let stmt_span = (am[0].unwrap(), am[1].unwrap());
                family_vars.insert(lhs.clone());
                alias_info
                    .entry(lhs)
                    .or_insert_with(|| (decl_a, decl_b, is_signed, vec![]))
                    .3
                    .push(stmt_span);
            }

            // Find consecutive +0 and +4 32-bit stores to the same pointer base whose RHS are in `family_vars`.
            let pair_store_re = re(
                r"\*\s*\(\s*\(\s*(?:u32|s32|unsigned\s+int|int)\s*\*\s*\)\s*(?:\(\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\+\s*0\s*\)|([A-Za-z_]\w*))\s*\)\s*=\s*([^;{}\n]+);\s*\*\s*\(\s*\(\s*(?:u32|s32|unsigned\s+int|int)\s*\*\s*\)\s*\(\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*([A-Za-z_]\w*)\s*\)\s*\+\s*4\s*\)\s*\)\s*=\s*([^;{}\n]+);",
            );

            let mut store_edits: Vec<(usize, usize, Vec<char>)> = vec![];
            let mut covered_ranges: Vec<(usize, usize)> = vec![];

            for pm in finditer(&pair_store_re, clean, part.opening, part.end) {
                let ptr0 = if let (Some(a), Some(b)) = (pm[2], pm[3]) {
                    text(clean, a, b)
                } else if let (Some(a), Some(b)) = (pm[4], pm[5]) {
                    text(clean, a, b)
                } else {
                    continue;
                };
                let rhs0 = text(clean, pm[6].unwrap(), pm[7].unwrap());
                let ptr1 = text(clean, pm[8].unwrap(), pm[9].unwrap());
                let rhs1 = text(clean, pm[10].unwrap(), pm[11].unwrap());
                if ptr0 != ptr1 {
                    continue;
                }
                if unwrap_family_var(&rhs0, &family_vars).is_none()
                    || unwrap_family_var(&rhs1, &family_vars).is_none()
                {
                    continue;
                }
                let (s0, s1) = (pm[0].unwrap(), pm[1].unwrap());
                let replacement = format!("*(({wide_ty} *) {ptr0}) = {ret_var};");
                store_edits.push((s0, s1, cs(&replacement)));
                covered_ranges.push((s0, s1));
            }

            if store_edits.is_empty() {
                continue;
            }

            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
            // 1. Widen `ret_var` declaration from 32-bit to `wide_ty`.
            edits.push((ret_ty_a, ret_ty_b, cs(&wide_ty)));
            // 2. Collapse +0/+4 32-bit store pairs into single 64-bit store.
            edits.extend(store_edits);
            // 3. Remove standalone `ret_var = 0;` clobbers.
            for (z0, z1) in &zero_clobber_spans {
                if !overlaps(&edits, *z0, *z1) {
                    edits.push((*z0, *z1, vec![]));
                }
            }
            // 4. Remove alias declarations and assignments, and rewrite remaining alias reads.
            for (alias, (decl_a, decl_b, is_signed, assign_spans)) in &alias_info {
                if !overlaps(&edits, *decl_a, *decl_b) {
                    edits.push((*decl_a, *decl_b, vec![]));
                }
                for &(a0, a1) in assign_spans {
                    if !overlaps(&edits, a0, a1) {
                        edits.push((a0, a1, vec![]));
                    }
                }
                let use_re = re(&format!(r"\b{alias}\b"));
                for um in finditer(&use_re, clean, part.opening, part.end) {
                    let (u0, u1) = (um[0].unwrap(), um[1].unwrap());
                    if overlaps(&edits, u0, u1) || covered_ranges.iter().any(|&(c0, c1)| u0 >= c0 && u1 <= c1) {
                        continue;
                    }
                    // Check if immediately preceded by a cast like `(u8)` / `(u16)` / `(u32)`.
                    let before = text(clean, u0.saturating_sub(16), u0);
                    let before_trim = before.trim_end();
                    let has_cast = before_trim.ends_with("(u8)")
                        || before_trim.ends_with("(s8)")
                        || before_trim.ends_with("(u16)")
                        || before_trim.ends_with("(s16)")
                        || before_trim.ends_with("(u32)")
                        || before_trim.ends_with("(s32)");
                    let repl = if has_cast {
                        ret_var.clone()
                    } else if *is_signed {
                        format!("(s32) {ret_var}")
                    } else {
                        format!("(u32) {ret_var}")
                    };
                    edits.push((u0, u1, cs(&repl)));
                }
            }

            let cand = edit(source, &edits);
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
                if out.len() >= MAX_CHILDREN {
                    return out;
                }
            }
        }
    }

    out
}

fn overlaps(edits: &[(usize, usize, Vec<char>)], a: usize, b: usize) -> bool {
    edits.iter().any(|&(e0, e1, _)| a < e1 && b > e0)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "wide_return_local_store.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(a: &str) -> Vec<char> {
    super::fmt::text(a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widens_u64_return_local_and_collapses_split_case8_stores() {
        let src = "\
s32 func_8022B460(void *, s32);
u64 func_8022B5E0(s32, u32);
void func_80225424(void *arg0, s32 *arg1, u32 arg2)
{
  u32 temp_ret;
  u32 temp_v0;
  u32 temp_v1;
  if (arg2 < 9U)
  {
    temp_ret = func_8022B5E0(*arg1, arg2);
    temp_v1 = (u32) ((u64) temp_ret);
    temp_v0 = temp_ret;temp_ret=0;
    *arg1 += arg2;
    switch (arg2)
    {
      case 1:
        *((u8 *) arg0) = (u8) temp_v1;
        return;

      case 2:
        *((u16 *) arg0) = (u16) temp_v1;
        return;

      case 4:
        *((u32 *) (((char *) arg0) + 0)) = temp_v1;
        return;

      case 8:
        *((u32 *) (((char *) arg0) + 0)) = temp_v0;
        *((u32 *) (((char *) arg0) + 4)) = ((u32) ((u64) temp_ret));
        return;

    }

  }
  else
  {
    func_8022B460(arg0, *arg1);
    *arg1 += arg2;
  }
}
";
        let res = variants(&cs(src), &cs("func_80225424"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert!(out.contains("u64 temp_ret;"), "{out}");
        assert!(!out.contains("temp_v0"), "{out}");
        assert!(!out.contains("temp_v1"), "{out}");
        assert!(!out.contains("temp_ret=0"), "{out}");
        assert!(out.contains("*((u8 *) arg0) = (u8) temp_ret;"), "{out}");
        assert!(out.contains("*((u16 *) arg0) = (u16) temp_ret;"), "{out}");
        assert!(
            out.contains("*((u32 *) (((char *) arg0) + 0)) = (u32) temp_ret;"),
            "{out}"
        );
        assert!(out.contains("*((u64 *) arg0) = temp_ret;"), "{out}");
    }

    #[test]
    fn skips_when_callee_is_32bit() {
        let src = "\
u32 helper(s32);
void f(void *arg0, s32 *arg1) {
  u32 t;
  t = helper(*arg1);
  *((u32 *) (((char *) arg0) + 0)) = t;
  *((u32 *) (((char *) arg0) + 4)) = t;
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
