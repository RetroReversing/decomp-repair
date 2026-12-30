//! Rust-only repair: stage indexed byte/element loads as a two-statement pointer advance (`p = base; p += off;`).
//!
//! On IDO 7.1 (-O2), an indexed load `temp = base[idx]` or a single-expression pointer sum
//! `ptr = base + idx` has two effects:
//! 1. Putting `temp` in a scalar local keeps the loaded value in a uopt register (`$t0`) instead
//!    of a ugen temporary, displacing `*arg1` and rotating the loop's registers.
//! 2. `ptr = base + idx` canonicalizes the `addu` with the offset first (`addu $v1, $t6, $a0`)
//!    and without parameter-copy scaffolding can spill `base` to `$s0` (+8-byte frame).
//!
//! Splitting the address computation into two statements (`ptr = base; ptr += idx;`) and reading
//! `*ptr` directly keeps `base` in `$a0` with zero stack frame, puts `base` first in `addu`
//! (`addu $v1, $a0, $t6`), keeps `ptr` in `$v1`, and lets ugen allocate the `lbu` temporary.
//!
//! Case: `aero-fighters-assaul` `func_8030AABC` (IDO 7.1 -O2, 132 insns):
//! - Saved best (`best.c`, `arg0_in` scaffolding + `pos = *arg1; temp = arg0[pos / 32];`): 465 -> 0
//!   in one combined child (each individual edit regresses: stripping scaffolding alone -> 1555,
//!   inlining `pos` alone -> 4770, single-expression `ptr = arg0 + (*arg1 / 32)` -> 1950 / 25).
//! - Single-expression `ptr = arg0 + (*arg1 / 32);` -> `ptr = arg0; ptr += (*arg1 / 32);`: 25 -> 0
//!   (and 1950 -> 0 without `arg0_in` scaffolding).

use super::aero_text::text;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_staged_pointer_add",
    families: &["ido_staged_pointer_add"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_staged_pointer_add";

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{ident}\b")), clean, from, to).len()
}

fn strip_param_in_and_empty_do(src: &[char], name: &[char]) -> Vec<char> {
    let mut cur = src.to_vec();
    for _ in 0..4 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let head_from = clean[..part.opening]
            .iter()
            .rposition(|&c| c == '(')
            .unwrap_or(0);
        let mut applied = false;
        for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_from, part.opening) {
            let base = text(clean, m[2].unwrap(), m[3].unwrap());
            let in_name = format!("{base}_in");
            let copy_pat = re(&format!(
                r"[ \t]*{b}\s*=\s*{b}_in\s*;[ \t]*\n(?:[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n)?",
                b = base
            ));
            if let Some(c) = finditer(&copy_pat, clean, part.opening, part.end)
                .first()
                .cloned()
            {
                let local_pat = re(&format!(
                    r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{b}\s*;[ \t]*\n",
                    b = base
                ));
                let Some(l) = finditer(&local_pat, clean, part.opening, c[0].unwrap())
                    .first()
                    .cloned()
                else {
                    continue;
                };
                let expected = if text(clean, c[0].unwrap(), c[1].unwrap()).contains("= 0") {
                    2
                } else {
                    1
                };
                if count_ident(clean, part.opening, part.end, &in_name) != expected {
                    continue;
                }
                let edits = vec![
                    (m[0].unwrap(), m[1].unwrap(), cs(&base)),
                    (l[0].unwrap(), l[1].unwrap(), vec![]),
                    (c[0].unwrap(), c[1].unwrap(), vec![]),
                ];
                cur = edit(&cur, &edits);
                applied = true;
                break;
            } else {
                // Parameter named `argN_in` used directly without a copy local (e.g. `arg3_in`).
                if count_ident(clean, part.opening, part.end, &base) == 0 {
                    let mut edits = vec![(m[0].unwrap(), m[1].unwrap(), cs(&base))];
                    for u in finditer(&re(&format!(r"\b{in_name}\b")), clean, part.opening, part.end)
                    {
                        edits.push((u[0].unwrap(), u[1].unwrap(), cs(&base)));
                    }
                    cur = edit(&cur, &edits);
                    applied = true;
                    break;
                }
            }
        }
        if !applied {
            break;
        }
    }
    // Also strip empty `do {} while (0);` fences and a redundant `i = 0;` right before it.
    if let Some(part) = view(&cur, name) {
        let fence_re = re(r"[ \t]*do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;[ \t]*\n");
        let edits: Vec<(usize, usize, Vec<char>)> =
            finditer(&fence_re, &part.clean, part.opening, part.end)
                .into_iter()
                .map(|m| (m[0].unwrap(), m[1].unwrap(), vec![]))
                .collect();
        if !edits.is_empty() {
            cur = edit(&cur, &edits);
        }
    }
    cur
}

fn collect_pointer_types(clean: &[char], hdr_start: usize, end: usize) -> HashMap<String, String> {
    let mut ptr_types = HashMap::new();
    let ptr_re = re(&format!(r"\b(u8|s8|char|u16|s16|u32|s32|f32)\s*\*\s*({IDENT})\b"));
    for m in finditer(&ptr_re, clean, hdr_start, end) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap());
        let var = text(clean, m[4].unwrap(), m[5].unwrap());
        ptr_types.entry(var).or_insert(ty);
    }
    ptr_types
}

/// Whether `lhs = base; lhs += n;` steps like `lhs = base + n;`: the two point at the same type, or both at bytes.
fn steps_alike(types: &HashMap<String, String>, lhs: &str, base: &str) -> bool {
    let byte = |t: &String| matches!(t.as_str(), "u8" | "s8" | "char");
    types.get(lhs).zip(types.get(base)).is_some_and(|(a, b)| a == b || byte(a) && byte(b))
}

fn split_pointer_add_variants(source: &[char], name: &[char], push: &mut impl FnMut(Vec<char>)) {
    let Some(part) = view(source, name) else {
        return;
    };
    let clean = &part.clean;
    let hdr_start = part.opening.saturating_sub(256);
    let ptr_types = collect_pointer_types(clean, hdr_start, part.end);
    if ptr_types.is_empty() {
        return;
    }

    // Form 1: `ptr = base + expr;`
    let add_re = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\+\s*([^;\n]+);"
    ));
    for m in finditer(&add_re, clean, part.opening, part.end) {
        let indent = text(source, m[2].unwrap(), m[3].unwrap());
        let lhs = text(clean, m[4].unwrap(), m[5].unwrap());
        let base = text(clean, m[6].unwrap(), m[7].unwrap());
        let off = text(source, m[8].unwrap(), m[9].unwrap());
        if lhs == base || !steps_alike(&ptr_types, &lhs, &base) {
            continue;
        }
        let repl = format!("{indent}{lhs} = {base};\n{indent}{lhs} += {off};");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }

    // Form 2: `ptr = &base[expr];`
    let idx_re = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*&\s*({IDENT})\s*\[([^\[\];\n]+)\]\s*;"
    ));
    for m in finditer(&idx_re, clean, part.opening, part.end) {
        let indent = text(source, m[2].unwrap(), m[3].unwrap());
        let lhs = text(clean, m[4].unwrap(), m[5].unwrap());
        let base = text(clean, m[6].unwrap(), m[7].unwrap());
        let off = text(source, m[8].unwrap(), m[9].unwrap());
        if lhs == base || !steps_alike(&ptr_types, &lhs, &base) {
            continue;
        }
        let repl = format!("{indent}{lhs} = {base};\n{indent}{lhs} += ({off});");
        push(edit(source, &[(m[0].unwrap(), m[1].unwrap(), cs(&repl))]));
    }
}

fn replace_temp_reads(src: &[char], from: usize, to: usize, temp: &str, ptr_name: &str, elem_ty: &str) -> Vec<(usize, usize, Vec<char>)> {
    let mut edits = Vec::new();
    let mut covered: Vec<(usize, usize)> = Vec::new();

    // First match `((u8) temp)` or `(u8) temp` when `elem_ty` matches the cast type.
    let cast_paren_re = re(&format!(r"\(\s*\(\s*{elem_ty}\s*\)\s*{temp}\s*\)"));
    for m in finditer(&cast_paren_re, src, from, to) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        covered.push((s, e));
        edits.push((s, e, cs(&format!("*{ptr_name}"))));
    }
    let cast_re = re(&format!(r"\(\s*{elem_ty}\s*\)\s*{temp}\b"));
    for m in finditer(&cast_re, src, from, to) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        if covered.iter().any(|&(cs, ce)| s >= cs && e <= ce) {
            continue;
        }
        covered.push((s, e));
        edits.push((s, e, cs(&format!("*{ptr_name}"))));
    }
    let plain_re = re(&format!(r"\b{temp}\b"));
    for m in finditer(&plain_re, src, from, to) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        if covered.iter().any(|&(cs, ce)| s >= cs && e <= ce) {
            continue;
        }
        edits.push((s, e, cs(&format!("*{ptr_name}"))));
    }
    edits
}

fn staged_index_temp_variants(source: &[char], name: &[char], push: &mut impl FnMut(Vec<char>)) {
    let Some(part) = view(source, name) else {
        return;
    };
    let clean = &part.clean;
    let hdr_start = part.opening.saturating_sub(256);
    let ptr_types = collect_pointer_types(clean, hdr_start, part.end);
    if ptr_types.is_empty() {
        return;
    }

    // Match `temp = base[idx];`
    let assign_re = re(&format!(
        r"([ \t]*)({IDENT})\s*=\s*({IDENT})\s*\[([^\[\];\n]+)\]\s*;"
    ));
    for m in finditer(&assign_re, clean, part.opening, part.end) {
        let indent = text(source, m[2].unwrap(), m[3].unwrap());
        let temp = text(clean, m[4].unwrap(), m[5].unwrap());
        let base = text(clean, m[6].unwrap(), m[7].unwrap());
        let idx_expr = text(source, m[8].unwrap(), m[9].unwrap());
        let Some(elem_ty) = ptr_types.get(&base) else {
            continue;
        };
        if temp == base || ptr_types.contains_key(&temp) {
            continue;
        }
        // Find declaration of `temp` inside the function.
        let decl_re = re(&format!(
            r"([ \t]*)(?:s32|u32|s16|u16|s8|u8|int|char)\s+{temp}\s*;"
        ));
        let Some(decl) = finditer(&decl_re, clean, part.opening, m[0].unwrap())
            .first()
            .cloned()
        else {
            continue;
        };
        // Ensure `temp` is only assigned at this statement (not reassigned elsewhere).
        let assign_temp_re = re(&format!(r"\b{temp}\s*=(?!=)"));
        if finditer(&assign_temp_re, clean, part.opening, part.end).len() != 1 {
            continue;
        }

        let ptr_name = format!("{temp}_ptr");
        let decl_indent = text(source, decl[2].unwrap(), decl[3].unwrap());
        let new_decl = format!("{decl_indent}{elem_ty} *{ptr_name};");
        let new_assign = format!("{indent}{ptr_name} = {base};\n{indent}{ptr_name} += ({idx_expr});");

        let mut edits = vec![
            (decl[0].unwrap(), decl[1].unwrap(), cs(&new_decl)),
            (m[0].unwrap(), m[1].unwrap(), cs(&new_assign)),
        ];
        edits.extend(replace_temp_reads(
            clean,
            m[1].unwrap(),
            part.end,
            &temp,
            &ptr_name,
            elem_ty,
        ));
        let staged = edit(source, &edits);
        push(staged.clone());

        // Check if immediately preceded by a dereference-cached local `pos = *p1;` whose `pos`
        // appears in `idx_expr`. If so, also emit the combined child that inlines `pos` -> `*p1`
        // and strips `argN_in` / `do {} while (0);` scaffolding.
        let pos_re = re(&format!(r"[ \t]*({IDENT})\s*=\s*\*\s*({IDENT})\s*;[ \t]*\n"));
        for pm in finditer(&pos_re, clean, part.opening, m[0].unwrap()) {
            let pos = text(clean, pm[2].unwrap(), pm[3].unwrap());
            let p1 = text(clean, pm[4].unwrap(), pm[5].unwrap());
            if pos == temp || pos == base || !ptr_types.contains_key(&p1) {
                continue;
            }
            if !idx_expr.contains(&pos) {
                continue;
            }
            // Ensure `pos` is only assigned once.
            let assign_pos_re = re(&format!(r"\b{pos}\s*=(?!=)"));
            if finditer(&assign_pos_re, clean, part.opening, part.end).len() != 1 {
                continue;
            }
            let pos_decl_re = re(&format!(
                r"[ \t]*(?:s32|u32|s16|u16|s8|u8|int|char)\s+{pos}\s*;[ \t]*\n"
            ));
            let Some(pos_decl) = finditer(&pos_decl_re, clean, part.opening, pm[0].unwrap())
                .first()
                .cloned()
            else {
                continue;
            };
            // Ensure `*p1` is not modified between `pm` and the last use of `pos`.
            let pos_uses = finditer(&re(&format!(r"\b{pos}\b")), clean, pm[1].unwrap(), part.end);
            if pos_uses.is_empty() {
                continue;
            }
            let last_use = pos_uses.last().unwrap()[1].unwrap();
            let p1_mod_re = re(&format!(r"\*\s*{p1}\s*(?:[+\-*/&|^]?=|\+\+|--)"));
            if !finditer(&p1_mod_re, clean, pm[1].unwrap(), last_use).is_empty() {
                continue;
            }

            let idx_inlined = {
                let idx_chars = cs(&idx_expr);
                let idx_edits: Vec<(usize, usize, Vec<char>)> =
                    finditer(&re(&format!(r"\b{pos}\b")), &idx_chars, 0, idx_chars.len())
                        .into_iter()
                        .map(|u| (u[0].unwrap(), u[1].unwrap(), cs(&format!("*{p1}"))))
                        .collect();
                text(&edit(&idx_chars, &idx_edits), 0, edit(&idx_chars, &idx_edits).len())
            };
            let new_assign_inlined =
                format!("{indent}{ptr_name} = {base};\n{indent}{ptr_name} += ({idx_inlined});");

            let mut comb_edits = vec![
                (pos_decl[0].unwrap(), pos_decl[1].unwrap(), vec![]),
                (decl[0].unwrap(), decl[1].unwrap(), cs(&new_decl)),
                (pm[0].unwrap(), pm[1].unwrap(), vec![]),
                (m[0].unwrap(), m[1].unwrap(), cs(&new_assign_inlined)),
            ];
            for u in finditer(&re(&format!(r"\b{pos}\b")), clean, m[1].unwrap(), part.end) {
                comb_edits.push((u[0].unwrap(), u[1].unwrap(), cs(&format!("*{p1}"))));
            }
            comb_edits.extend(replace_temp_reads(
                clean,
                m[1].unwrap(),
                part.end,
                &temp,
                &ptr_name,
                elem_ty,
            ));
            let comb = edit(source, &comb_edits);
            push(comb.clone());
            let stripped = strip_param_in_and_empty_do(&comb, name);
            if stripped != comb {
                push(stripped);
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    split_pointer_add_variants(source, name, &mut push);
    staged_index_temp_variants(source, name, &mut push);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_staged_pointer_add.variants" => {
            let v = variants(&text_arg(a[0]), &text_arg(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_arg(s: &str) -> Vec<char> {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_str(v: &[char]) -> String {
        v.iter().collect()
    }

    #[test]
    fn splits_pointer_add_assignment() {
        let src = cs(
            "void f(u8 *arg0, s32 *arg1, s32 *arg2, s32 arg3) {\n\
             \x20   s32 i;\n\
             \x20   u8 *ptr;\n\
             \x20   *arg2 = 0;\n\
             \x20   for (i = 0; i < arg3; i++) {\n\
             \x20       ptr = arg0 + (*arg1 / 32);\n\
             \x20       *arg2 |= ((s32)(*ptr & (1 << (*arg1 % 32))) >> (*arg1 % 32)) << i;\n\
             \x20       *arg1 += 1;\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.iter().any(|(fam, t)| {
            to_str(fam) == FAMILY
                && to_str(t).contains("ptr = arg0;\n        ptr += (*arg1 / 32);")
        }));
    }

    #[test]
    fn keeps_an_add_across_pointee_types() {
        let src = |lhs: &str| cs(&format!("void f(u8 *a) {{\n    {lhs} *p;\n    p = a + 4;\n    g(p);\n}}\n"));
        assert!(variants(&src("s32"), &cs("f")).is_empty());
        assert!(!variants(&src("s8"), &cs("f")).is_empty());
    }

    #[test]
    fn stages_indexed_temp_from_saved_best() {
        let src = cs(
            "void func_8030AABC(u8 * arg0_in, s32 * arg1_in, s32 * arg2_in, s32 arg3_in)\n\
             {\n\
             \x20   u8 * arg0;\n\
             \x20   s32 * arg1;\n\
             \x20   s32 * arg2;\n\
             \x20 s32 i;\n\
             \x20 s32 pos;\n\
             \x20 s32 temp;\n\
             \x20   arg0 = arg0_in;\n\
             \x20   arg1 = arg1_in;\n\
             \x20   arg2 = arg2_in;\n\
             \x20   i = 0;\n\
             \x20   do {} while (0);\n\
             \x20 *arg2 = 0;\n\
             \x20 for (i = 0; i < arg3_in; i++) {\n\
             \x20   pos = *arg1;\n\
             \x20   temp = arg0[pos / 32];\n\
             \x20   *arg2 |= ((s32)(((u8) temp) & (1 << (pos % 32))) >> (pos % 32)) << i;\n\
             \x20   *arg1 += 1;\n\
             \x20 }\n\
             }\n",
        );
        let res = variants(&src, &cs("func_8030AABC"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_str(t);
            s.contains("void func_8030AABC(u8 * arg0, s32 * arg1, s32 * arg2, s32 arg3)")
                && s.contains("u8 *temp_ptr;")
                && s.contains("temp_ptr = arg0;")
                && s.contains("temp_ptr += (*arg1 / 32);")
                && s.contains("*temp_ptr")
                && !s.contains("pos = *arg1;")
        }));
    }

    #[test]
    fn stages_indexed_temp_plain_loop() {
        let src = cs(
            "void f(u8 *buf, s32 n, s32 *out) {\n\
             \x20   s32 i;\n\
             \x20   s32 val;\n\
             \x20   for (i = 0; i < n; i++) {\n\
             \x20       val = buf[i / 4];\n\
             \x20       *out += val;\n\
             \x20   }\n\
             }\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.iter().any(|(_, t)| {
            let s = to_str(t);
            s.contains("u8 *val_ptr;")
                && s.contains("val_ptr = buf;")
                && s.contains("val_ptr += (i / 4);")
                && s.contains("*out += *val_ptr;")
        }));
    }

    #[test]
    fn no_variants_when_no_pointer_index() {
        let src = cs("s32 f(s32 a, s32 b) {\n    return a + b;\n}\n");
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
