//! Rust-only repair: collapse a CSE-duplicated subobject call argument (`f(base, ..., expr, expr)` -> `f(expr)`).
//!
//! Under IDO 7.1 `-O2`, when a function calls a 1-arg method on a subobject `p + off` and also passes `p + off`
//! as `$a2` to a later call, IDO computes `addiu $a2, $a0, off; move $a0, $a2; jal callee; sw $a2, slot($sp)`.
//! m2c misreads the live `$a0`/`$a1`/`$a2` registers as a 3- or 4-arg call with duplicated `p + off`
//! (`callee(arg0, arg1, (arg0 + 0x70), (arg0 + 0x70))`). Earlier search runs also wrap the function in
//! `arg0_in` / `arg0 = arg0_in; arg0_in = 0;` and `do { ... } while (0);` scaffolding and reuse `temp_v0`.
//!
//! Because removing the scaffold, collapsing the bogus multi-arg call to 1 arg, and splitting a reused
//! `temp_v0` local (which restores IDO's 4-byte local frame slot) each regress or stall alone, this module
//! emits:
//! 1. `call_cse_subobject_collapse`: collapse the call + its prototype to `callee(expr)`.
//! 2. `call_cse_subobject_collapse_clean`: also strip `argN_in` parameter-copy scaffolding (even when `argN_in`
//!    is referenced before the copy) and `do { ... } while (0);` wrappers.
//! 3. `call_cse_subobject_collapse_split_temp`: also split a reused local (`temp_v0` assigned >= 2 times) at
//!    its second assignment into `temp_v0_2`.
use super::aero_text::text;
use super::csource::strip;
use super::integer_repair_support::{edit, split_args, view};
use super::pattern_repairs::{close_paren, finditer, re, re_m, slice, whole_group, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "call_cse_subobject_collapse",
    families: &[
        "call_cse_subobject_collapse",
        "call_cse_subobject_collapse_clean",
        "call_cse_subobject_collapse_split_temp",
    ],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const F_BASE: &str = "call_cse_subobject_collapse";
const F_CLEAN: &str = "call_cse_subobject_collapse_clean";
const F_SPLIT: &str = "call_cse_subobject_collapse_split_temp";
const LIMIT: usize = 12;

fn strip_outer_parens(s: &[char]) -> Vec<char> {
    let mut cur = strip(s).to_vec();
    while whole_group(&cur) {
        cur = strip(&cur[1..cur.len() - 1]).to_vec();
    }
    cur
}

fn is_subobject_expr(s: &[char]) -> bool {
    let t: String = s.iter().collect();
    (t.contains('+') || t.contains('-') || t.contains('&') || t.contains("->"))
        && !t.contains(';')
        && !t.contains(',')
}

fn proto_edits(clean: &[char], fn_span: (usize, usize), callee: &[char]) -> Vec<Edit> {
    let mut edits = vec![];
    let esc: String = escape(callee).iter().collect();
    let pat = re_m(&format!(
        r"^[^\n;{{}}#]*?(?<![\w.>]){esc}\s*\(((?:[^(){{}};]|\([^(){{}};]*\))*)\)\s*;"
    ));
    for hit in finditer(&pat, clean, 0, clean.len()) {
        let start = hit[0].unwrap();
        if fn_span.0 <= start && start < fn_span.1 {
            continue;
        }
        let inner = slice(clean, hit[2].unwrap(), hit[3].unwrap());
        let ps = split_args(inner);
        if ps.len() <= 1 || inner.windows(3).any(|w| w == ['.', '.', '.']) {
            continue;
        }
        edits.push((hit[2].unwrap(), hit[3].unwrap(), cs("void *")));
    }
    edits
}

/// Strip `argN_in` parameter copy scaffolding (including earlier uses of `argN_in`) and `do { ... } while (0);` wrappers.
fn strip_scaffold(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let mut cur = source.to_vec();
    let mut changed = false;

    // 1. Drop `argN_in` parameter copy scaffold even when `argN_in` is used before `argN = argN_in; argN_in = 0;`
    if let Some(part) = view(&cur, name) {
        let clean = &part.clean;
        let head_from = clean[..part.opening]
            .iter()
            .rposition(|&c| c == '\n')
            .map_or(0, |p| p);
        let mut edits: Vec<Edit> = vec![];
        for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_from, part.opening) {
            let base = text(clean, m[2].unwrap(), m[3].unwrap());
            let copy = re(&format!(
                r"[ \t]*{b}\s*=\s*{b}_in\s*;[ \t]*\n[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n?",
                b = base
            ));
            let Some(c) = finditer(&copy, clean, part.opening, part.end).first().cloned() else {
                continue;
            };
            let local = re(&format!(
                r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]*{b}\s*;[ \t]*\n?",
                b = base
            ));
            let Some(l) = finditer(&local, clean, part.opening, c[0].unwrap()).first().cloned() else {
                continue;
            };
            edits.push((m[0].unwrap(), m[1].unwrap(), cs(&base)));
            edits.push((l[0].unwrap(), l[1].unwrap(), vec![]));
            edits.push((c[0].unwrap(), c[1].unwrap(), vec![]));
            for u in finditer(&re(&format!(r"\b{base}_in\b")), clean, part.opening, part.end) {
                let us = u[0].unwrap();
                let ue = u[1].unwrap();
                if us >= c[0].unwrap() && ue <= c[1].unwrap() {
                    continue;
                }
                edits.push((us, ue, cs(&base)));
            }
        }
        if !edits.is_empty() {
            cur = edit(&cur, &edits);
            changed = true;
        }
    }

    // 2. Unwrap single-line `do { ... } while (0);` wrappers (up to 3 nesting levels).
    let do_empty = re(r"[ \t]*do\s*\{\s*\}\s*while\s*\(\s*0\s*\)\s*;[ \t]*\n?");
    let do_wrap = re(r"do\s*\{\s*([^{}\n]+?)\s*\}\s*while\s*\(\s*0\s*\)\s*;");
    for _ in 0..3 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut edits: Vec<Edit> = vec![];
        for m in finditer(&do_empty, clean, part.opening, part.end) {
            edits.push((m[0].unwrap(), m[1].unwrap(), vec![]));
        }
        if !edits.is_empty() {
            cur = edit(&cur, &edits);
            changed = true;
            continue;
        }
        for m in finditer(&do_wrap, clean, part.opening, part.end) {
            let inner = strip(slice(&cur, m[2].unwrap(), m[3].unwrap())).to_vec();
            edits.push((m[0].unwrap(), m[1].unwrap(), inner));
        }
        if edits.is_empty() {
            break;
        }
        cur = edit(&cur, &edits);
        changed = true;
    }

    changed.then_some(cur)
}

/// Split a reused pointer/scalar local (`T *tmp;` or `T tmp;` assigned >= 2 times) at its 2nd assignment into `tmp_2`.
fn split_reused_local(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let decl_re = re_m(r"^([ \t]*)([A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*\s*\*?\s*)(temp_\w+)\s*;[ \t]*$");
    for d in finditer(&decl_re, clean, part.opening, part.end) {
        let indent = slice(source, d[2].unwrap(), d[3].unwrap());
        let ty = slice(source, d[4].unwrap(), d[5].unwrap());
        let var = text(clean, d[6].unwrap(), d[7].unwrap());
        let new_var = format!("{var}_2");
        if finditer(&re(&format!(r"\b{new_var}\b")), clean, part.opening, part.end)
            .first()
            .is_some()
        {
            continue;
        }
        let assign_re = re_m(&format!(r"^[ \t]*{var}\s*=(?!=)"));
        let assigns = finditer(&assign_re, clean, d[1].unwrap(), part.end);
        if assigns.len() < 2 {
            continue;
        }
        let split_at = assigns[1][0].unwrap();
        let mut edits: Vec<Edit> = vec![];
        let mut new_decl = vec!['\n'];
        new_decl.extend_from_slice(indent);
        new_decl.extend_from_slice(ty);
        new_decl.extend(new_var.chars());
        new_decl.push(';');
        edits.push((d[1].unwrap(), d[1].unwrap(), new_decl));
        for u in finditer(&re(&format!(r"\b{var}\b")), clean, split_at, part.end) {
            edits.push((u[0].unwrap(), u[1].unwrap(), cs(&new_var)));
        }
        return Some(edit(source, &edits));
    }
    None
}

/// Drop a hallucinated trailing `this` argument on an m2c C++ virtual call:
/// `(*(R (**)(P0, P1, P2))((s8 *)vt + off))((*(s16 *)((s8 *)vt + adj)) + obj, a1, obj)`
/// -> `(*(R (**)(P0, P1))((s8 *)vt + off))((*(s16 *)((s8 *)vt + adj)) + obj, a1)`.
fn trim_vcall_trailing_this(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let vcall_re = re(r"\(\*\([A-Za-z_]\w*\s*\(\*\*\)\(([^()]+)\)\)\([^;]+\)\)\(");
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&vcall_re, clean, part.opening, part.end) {
        let params_s = hit[2].unwrap();
        let params_e = hit[3].unwrap();
        let params_inner = slice(clean, params_s, params_e);
        let ps = split_args(params_inner);
        if ps.len() < 2 {
            continue;
        }
        let open_p = hit[1].unwrap() - 1;
        let Some(close_end) = close_paren(clean, open_p) else {
            continue;
        };
        let close_p = close_end - 1;
        let args_inner = slice(clean, open_p + 1, close_p);
        let args = split_args(args_inner);
        if args.len() != ps.len() {
            continue;
        }
        let arg0 = strip(slice(source, open_p + 1 + args[0].0, open_p + 1 + args[0].1));
        let last_arg = strip(slice(
            source,
            open_p + 1 + args[args.len() - 1].0,
            open_p + 1 + args[args.len() - 1].1,
        ));
        let last_str: String = last_arg.iter().collect();
        if last_str.is_empty() || !last_str.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        // Check that arg0 has `+ <last_arg>` (e.g. `(*(s16 *)((s8 *)temp_v0 + 0xB0)) + arg3`).
        let arg0_str: String = arg0.iter().collect();
        let tail_pat = format!("+ {last_str}");
        let tail_pat_tight = format!("+{last_str}");
        if !(arg0_str.ends_with(&tail_pat) || arg0_str.ends_with(&tail_pat_tight)) {
            continue;
        }
        let new_params = slice(source, params_s, params_s + ps[ps.len() - 2].1).to_vec();
        let new_args = slice(source, open_p + 1, open_p + 1 + args[args.len() - 2].1).to_vec();
        edits.push((params_s, params_e, new_params));
        edits.push((open_p + 1, close_p, new_args));
    }
    if edits.is_empty() {
        None
    } else {
        Some(edit(source, &edits))
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let call_re = re(r"(?<![\w.>])([A-Za-z_]\w*)\s*\(");
    let mut out = vec![];

    for hit in finditer(&call_re, clean, part.opening, part.end) {
        if out.len() >= LIMIT {
            break;
        }
        let callee = slice(clean, hit[2].unwrap(), hit[3].unwrap());
        if ["if", "while", "for", "switch", "return", "sizeof"]
            .iter()
            .any(|k| callee == cs(k).as_slice())
        {
            continue;
        }
        let open_p = hit[1].unwrap() - 1;
        let Some(close_end) = close_paren(clean, open_p) else {
            continue;
        };
        let close_p = close_end - 1;
        let inner = slice(clean, open_p + 1, close_p);
        let args = split_args(inner);
        if args.len() < 2 {
            continue;
        }
        let norm_args: Vec<Vec<char>> = args
            .iter()
            .map(|&(a, b)| strip_outer_parens(slice(source, open_p + 1 + a, open_p + 1 + b)))
            .collect();

        // Find a duplicated subobject expression among arguments (e.g. `f(arg0, arg1, (arg0 + 0x70), (arg0 + 0x70))`).
        let mut dup_expr: Option<Vec<char>> = None;
        for i in 0..norm_args.len() {
            if !is_subobject_expr(&norm_args[i]) {
                continue;
            }
            if norm_args[i + 1..].iter().any(|other| other == &norm_args[i]) {
                dup_expr = Some(norm_args[i].clone());
                break;
            }
        }
        let Some(expr) = dup_expr else {
            continue;
        };

        let mut edits = proto_edits(clean, (part.opening, part.end), callee);
        edits.push((open_p + 1, close_p, expr));
        let v_base = edit(source, &edits);
        out.push((cs(F_BASE), v_base.clone()));

        let cleaned = strip_scaffold(&v_base, name);
        let v_clean_base = cleaned.as_ref().unwrap_or(&v_base);
        let v_vcall = trim_vcall_trailing_this(v_clean_base, name);
        if let Some(ref v_clean) = cleaned {
            out.push((cs(F_CLEAN), v_clean.clone()));
        }
        if let Some(ref v_vc) = v_vcall {
            out.push((cs(F_CLEAN), v_vc.clone()));
        }
        let split_input = v_vcall.as_ref().unwrap_or(v_clean_base);
        if let Some(v_split) = split_reused_local(split_input, name) {
            out.push((cs(F_SPLIT), v_split));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_cse_subobject_collapse.variants" => {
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
    fn collapses_duplicated_subobject_call_with_scaffold_and_temp_split() {
        let src = cs(concat!(
            "s32 callee(u8 *arg0, s32 arg1, void *, void *);\n",
            "void *other(s32, s32);\n",
            "s32 f(u8 *arg0_in, s32 arg1, s32 arg2, u8 *arg3) {\n",
            "  u8 * arg0;\n",
            "    void *temp_v0;\n",
            "    (*(s32 *)((s8 *)arg0_in + 0x14)) = arg1;\n",
            "  arg0 = arg0_in;\n",
            "  arg0_in = 0;\n",
            "    do {  } while (0);\n",
            "    callee(arg0, arg1, (arg0 + 0x70), (arg0 + 0x70));\n",
            "    do { use((arg0 + 0x70)); } while (0);\n",
            "    temp_v0 = (*(s32 **)((s8 *)arg3 + 0x1A0));\n",
            "    (*(s32 (**)(void *, s32, void *))((s8 *)temp_v0 + 0xB4))((*(s16 *)((s8 *)temp_v0 + 0xB0)) + arg3, 4, arg3);\n",
            "    temp_v0 = other(arg1, 1);\n",
            "    finish(temp_v0);\n",
            "    return 1;\n",
            "}\n",
        ));
        let res = variants(&src, &cs("f"));
        assert_eq!(res.len(), 4);
        let fams: Vec<String> = res.iter().map(|(f, _)| f.iter().collect()).collect();
        assert_eq!(fams, vec![F_BASE, F_CLEAN, F_CLEAN, F_SPLIT]);
        let split_text: String = res[3].1.iter().collect();
        assert!(split_text.contains("s32 callee(void *);"));
        assert!(split_text.contains("s32 f(u8 *arg0, s32 arg1, s32 arg2, u8 *arg3) {"));
        assert!(!split_text.contains("arg0_in"));
        assert!(!split_text.contains("while (0)"));
        assert!(split_text.contains("callee(arg0 + 0x70);"));
        assert!(split_text.contains("(*(s32 (**)(void *, s32))((s8 *)temp_v0 + 0xB4))((*(s16 *)((s8 *)temp_v0 + 0xB0)) + arg3, 4);"));
        assert!(split_text.contains("void *temp_v0_2;"));
        assert!(split_text.contains("temp_v0_2 = other(arg1, 1);"));
        assert!(split_text.contains("finish(temp_v0_2);"));
    }

    #[test]
    fn no_match_without_duplicated_subobject_arg() {
        let src = cs("s32 callee(void *, s32);\ns32 f(u8 *arg0, s32 arg1) {\n    callee(arg0, arg1);\n    return 1;\n}\n");
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
