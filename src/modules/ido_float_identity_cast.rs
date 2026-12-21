//! Prevent IDO 7.1 `-O2` from folding `1.0f` out of a float multiply by
//! casting the double literal `1.0` to the float type (`(f32)1.0`) and
//! commuting `K * one` / `K * 1.0f` to put the `1.0` factor on the left in one step.
//!
//! Hypothesis (observed on `ido-7.1 -O2 -mips2` without compiler source):
//! `one = 1.0f; one * 255.0f` or `1.0f * k255` folds the multiply by `1.0f` away,
//! while `255.0f * one` or `k255 * 1.0f` keeps `mul.s dst, $f0, $f6` with swapped
//! operands. Writing `one = (f32)1.0;` with `one * 255.0f` (closed `func_8029F9FC`,
//! 5 -> 0) or inline `(f32)1.0 * k255` without adding a local (closed `func_802B1F64`,
//! 5 -> 0, where adding a local shifted stack spills) preserves
//! `lui 0x3f80; mtc1; mul.s dst, $f6, $f0`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_identity_cast";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 115,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: true,
    sdk: false,
};

const SIMPLE_OPERAND: &str = r"(?:[0-9]+\.[0-9]*(?:[eE][+-]?[0-9]+)?[fF]?|[0-9]+[eE][+-]?[0-9]+[fF]?|[A-Za-z_]\w*)";

struct FloatOneInit {
    var: String,
    ty: String,
    lit_start: usize,
    lit_end: usize,
}

fn find_float_one_inits(clean: &[char], body_start: usize, body_end: usize) -> Vec<FloatOneInit> {
    let body = &clean[body_start..body_end];
    let mut out = Vec::new();
    let mut seen = Vec::new();

    // 1. Declaration with initializer: `f32 one = 1.0f;`
    let decl_init = re(&format!(
        r"(?m)^\s*(?:register\s+)?(f32|float)\s+({IDENT})\s*=\s*(1\.0+[fF])\s*;"
    ));
    for m in finditer(&decl_init, body, 0, body.len()) {
        let ty: String = group(body, &m, 1).iter().collect();
        let var: String = group(body, &m, 2).iter().collect();
        let (ls, le) = span(&m, 3);
        if !seen.contains(&var) {
            seen.push(var.clone());
            out.push(FloatOneInit {
                var,
                ty,
                lit_start: body_start + ls,
                lit_end: body_start + le,
            });
        }
    }

    // 2. Separate declaration + assignment: `f32 one; ... one = 1.0f;`
    let decl_only = re(&format!(
        r"(?m)^\s*(?:register\s+)?(f32|float)\s+({IDENT})\s*;"
    ));
    for m in finditer(&decl_only, body, 0, body.len()) {
        let ty: String = group(body, &m, 1).iter().collect();
        let var: String = group(body, &m, 2).iter().collect();
        if seen.contains(&var) {
            continue;
        }
        let assign_pat = re(&format!(r"(?m)^\s*{var}\s*=\s*(1\.0+[fF])\s*;"));
        let assigns = finditer(&assign_pat, body, 0, body.len());
        if assigns.len() != 1 {
            continue;
        }
        let (ls, le) = span(&assigns[0], 1);
        seen.push(var.clone());
        out.push(FloatOneInit {
            var,
            ty,
            lit_start: body_start + ls,
            lit_end: body_start + le,
        });
    }

    // Filter out locals that are reassigned or address-taken.
    out.into_iter()
        .filter(|init| {
            let addr = re(&format!(r"(?&)\s*{}\b", init.var));
            if addr.search(body, 0).is_some() {
                return false;
            }
            let any_write = re(&format!(
                r"\b{}\s*(?:=(?!=)|[+\-*/]=)",
                init.var
            ));
            finditer(&any_write, body, 0, body.len()).len() == 1
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start = part.opening + 1;
    let body_end = part.end - 1;
    let body = &part.clean[body_start..body_end];
    let inits = find_float_one_inits(&part.clean, body_start, body_end);
    let mut out = Vec::new();
    for init in inits {
        let cast_lit = cs(&format!("({})1.0", init.ty));
        let rhs_mul = re(&format!(
            r"\b({SIMPLE_OPERAND})\s*\*\s*({})\b",
            init.var
        ));
        let lhs_mul = re(&format!(
            r"\b({})\s*\*\s*({SIMPLE_OPERAND})",
            init.var
        ));

        // Combined edit: cast `1.0f` -> `(f32)1.0` AND commute `K * var` -> `var * K`.
        let rhs_matches = finditer(&rhs_mul, body, 0, body.len());
        for m in &rhs_matches {
            let (ms, me) = span(m, 0);
            let lhs_tok: String = group(body, m, 1).iter().collect();
            if lhs_tok == init.var {
                continue;
            }
            // Do not commute if chained with another multiplicative operator.
            let prev_non_ws = body[..ms].iter().rev().find(|c| !c.is_whitespace()).copied();
            let next_non_ws = body[me..].iter().find(|c| !c.is_whitespace()).copied();
            if matches!(prev_non_ws, Some('*' | '/' | '%'))
                || matches!(next_non_ws, Some('*' | '/' | '%'))
            {
                continue;
            }
            let mul_start = body_start + ms;
            let mul_end = body_start + me;
            if mul_start <= init.lit_end {
                continue;
            }
            let swapped = cs(&format!("{} * {}", init.var, lhs_tok));
            out.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (init.lit_start, init.lit_end, cast_lit.clone()),
                        (mul_start, mul_end, swapped),
                    ],
                ),
            ));
            if out.len() == LIMIT {
                return out;
            }
        }

        // If `var * K` is already on the left, cast `1.0f` -> `(f32)1.0` alone
        // so IDO preserves the multiply instead of folding `1.0f * K`.
        if lhs_mul.search(body, 0).is_some() {
            out.push((
                cs(FAMILY),
                edit(source, &[(init.lit_start, init.lit_end, cast_lit)]),
            ));
            if out.len() == LIMIT {
                return out;
            }
        }
    }

    // Inline `1.0f` multiplies (without introducing a local, which can shift stack spills):
    // 1. `X * 1.0f` -> `(f32)1.0 * X` (commute + double-literal cast in one step).
    // 2. `1.0f * X` -> `(f32)1.0 * X` (prevent IDO 7.1 from folding `1.0f * X`).
    let inline_ty = if re(r"\bf32\b").search(&part.clean, 0).is_some() {
        "f32"
    } else {
        "float"
    };
    let inline_rhs = re(&format!(r"\b({SIMPLE_OPERAND})\s*\*\s*(1\.0+[fF])\b"));
    let call_arg_one = re(r"[(,]\s*(1\.0+[fF])\s*[,)]");
    let call_arg_one_spans: Vec<(usize, usize)> = finditer(&call_arg_one, body, 0, body.len())
        .into_iter()
        .map(|m| {
            let (ls, le) = span(&m, 1);
            (body_start + ls, body_start + le)
        })
        .collect();
    for m in finditer(&inline_rhs, body, 0, body.len()) {
        let (ms, me) = span(&m, 0);
        let lhs_tok: String = group(body, &m, 1).iter().collect();
        let prev_non_ws = body[..ms].iter().rev().find(|c| !c.is_whitespace()).copied();
        let next_non_ws = body[me..].iter().find(|c| !c.is_whitespace()).copied();
        if matches!(prev_non_ws, Some('*' | '/' | '%' | '.'))
            || matches!(next_non_ws, Some('*' | '/' | '%'))
        {
            continue;
        }
        let replacement = cs(&format!("({inline_ty})1.0 * {lhs_tok}"));
        let cand = edit(source, &[(body_start + ms, body_start + me, replacement.clone())]);
        if !out.iter().any(|(_, c)| c == &cand) {
            out.push((cs(FAMILY), cand));
            if out.len() == LIMIT {
                return out;
            }
        }
        // Combined child: when the function also passes `1.0f` as a call argument,
        // cast those call arguments to `(f32)1.0` together so IDO 7.1 does not CSE
        // the remaining `1.0f` call argument into an FP register (`mtc1`/`mfc1`).
        let extra_args: Vec<(usize, usize)> = call_arg_one_spans
            .iter()
            .copied()
            .filter(|&(as_, ae)| ae <= body_start + ms || as_ >= body_start + me)
            .collect();
        if !extra_args.is_empty() {
            let cast_one = cs(&format!("({inline_ty})1.0"));
            let mut edits: Vec<(usize, usize, Vec<char>)> = extra_args
                .iter()
                .map(|&(as_, ae)| (as_, ae, cast_one.clone()))
                .collect();
            edits.push((body_start + ms, body_start + me, replacement));
            edits.sort_by_key(|(s, _, _)| *s);
            let combined = edit(source, &edits);
            if !out.iter().any(|(_, c)| c == &combined) {
                out.push((cs(FAMILY), combined));
                if out.len() == LIMIT {
                    return out;
                }
            }
        }
    }

    let inline_lhs = re(&format!(r"\b(1\.0+[fF])\s*\*\s*({SIMPLE_OPERAND})"));
    for m in finditer(&inline_lhs, body, 0, body.len()) {
        let (ms, me) = span(&m, 0);
        let (ls, le) = span(&m, 1);
        let prev_non_ws = body[..ms].iter().rev().find(|c| !c.is_whitespace()).copied();
        let next_non_ws = body[me..].iter().find(|c| !c.is_whitespace()).copied();
        if matches!(prev_non_ws, Some('*' | '/' | '%' | '.' | ')'))
            || matches!(next_non_ws, Some('*' | '/' | '%'))
        {
            continue;
        }
        let replacement = cs(&format!("({inline_ty})1.0"));
        let cand = edit(source, &[(body_start + ls, body_start + le, replacement)]);
        if !out.iter().any(|(_, c)| c == &cand) {
            out.push((cs(FAMILY), cand));
            if out.len() == LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_identity_cast.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn casts_one_and_swaps_rhs_multiply_together() {
        let before = "\
void func_8029F9FC(void *arg0, f32 arg1) {
    s16 c;
    f32 one;

    one = 1.0f;
    *(s16 *)((u8 *)arg0 + 0x160) = (s16)(arg1 * 255.0f);
    c = (s16)(255.0f * one);
    *(s16 *)((u8 *)arg0 + 0x166) = c;
}
";
        let expected = "\
void func_8029F9FC(void *arg0, f32 arg1) {
    s16 c;
    f32 one;

    one = (f32)1.0;
    *(s16 *)((u8 *)arg0 + 0x160) = (s16)(arg1 * 255.0f);
    c = (s16)(one * 255.0f);
    *(s16 *)((u8 *)arg0 + 0x166) = c;
}
";
        let out = variants(&cs(before), &cs("func_8029F9FC"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))));
    }

    #[test]
    fn casts_one_for_existing_lhs_multiply_and_decl_init() {
        let before = "\
void f(f32 *dst) {
    float one = 1.0f;
    *dst = one * 255.0f;
}
";
        let expected = "\
void f(f32 *dst) {
    float one = (float)1.0;
    *dst = one * 255.0f;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))));
    }

    #[test]
    fn ignores_reassigned_or_address_taken_local() {
        let reassigned = "\
void f(f32 *dst) {
    f32 one = 1.0f;
    one = 2.0f;
    *dst = 255.0f * one;
}
";
        let addr_taken = "\
void f(f32 *dst, f32 **out) {
    f32 one = 1.0f;
    *out = &one;
    *dst = 255.0f * one;
}
";
        assert!(variants(&cs(reassigned), &cs("f")).is_empty());
        assert!(variants(&cs(addr_taken), &cs("f")).is_empty());
    }

    #[test]
    fn casts_and_commutes_inline_rhs_one_literal() {
        let before = "\
void func_802B1F64(u8 *arg0) {
    s32 temp_ft2;
    f32 k255;

    k255 = 255.0f;
    temp_ft2 = (s32)(k255 * 1.0f);
    *(s16 *)(arg0 + 0x4CE) = (s16)temp_ft2;
}
";
        let expected = "\
void func_802B1F64(u8 *arg0) {
    s32 temp_ft2;
    f32 k255;

    k255 = 255.0f;
    temp_ft2 = (s32)((f32)1.0 * k255);
    *(s16 *)(arg0 + 0x4CE) = (s16)temp_ft2;
}
";
        let out = variants(&cs(before), &cs("func_802B1F64"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))), "{out:?}");
    }

    #[test]
    fn casts_inline_lhs_one_literal() {
        let before = "\
void f(float *dst, float k) {
    *dst = 1.0f * k;
}
";
        let expected = "\
void f(float *dst, float k) {
    *dst = (float)1.0 * k;
}
";
        let out = variants(&cs(before), &cs("f"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))), "{out:?}");
    }

    #[test]
    fn casts_inline_rhs_one_together_with_call_arg_one() {
        let before = "\
void func_8029E704(u8 *arg0) {
    s32 i;
    f32 k;

    foo(arg0, 3, 1.0f);
    k = 255.0f;
    i = (s32)(k * 1.0f);
    *(s16 *)(arg0 + 0x17A) = i;
}
";
        let expected = "\
void func_8029E704(u8 *arg0) {
    s32 i;
    f32 k;

    foo(arg0, 3, (f32)1.0);
    k = 255.0f;
    i = (s32)((f32)1.0 * k);
    *(s16 *)(arg0 + 0x17A) = i;
}
";
        let out = variants(&cs(before), &cs("func_8029E704"));
        assert!(out.contains(&(cs(FAMILY), cs(expected))), "{out:?}");
    }

    #[test]
    fn ignores_non_one_float_literal_suffix() {
        let before = "\
void f(float *dst, float k) {
    *dst = 21.0f * k;
}
";
        assert!(variants(&cs(before), &cs("f")).is_empty());
    }
}
