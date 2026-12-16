//! Rust-only repair: shrink an oversized IDO stack frame by combining safe redundant-local
//! eliminations (redundant `argN_in` parameter copy removal, constant-offset pointer alias
//! inlining, next-statement single-use load inlining, and merging non-overlapping pointer
//! temporaries) with growing an undersized `N = 4k - 1` stack array to `N + 1`.
//!
//! ```text
//! void f(u8 *arg0_in, ...) {              void f(u8 *arg0, ...) {
//!     u8 *arg0;                               void *temp_v0_3;
//!     void *sp34;                             u8 *temp_v0;
//!     void *temp_a0_2;                        ...
//!     u8 *temp_v0;                            func_A((arg0 + 0x1B4), ...);
//!     void *temp_v0_2;                ->      temp_v0 = func_B((arg0 + 0x1B4));
//!     void *temp_v0_3;                        ... inline temp_v1 ...
//!     void *temp_v1;                          temp_v0 = *(s32 **)(arg0 + 0x14);
//!     arg0 = arg0_in;                         ...
//!     ...                                     case 2: if (...) { s32 sp38[16]; ... }
//!     case 2: if (...) { s32 sp38[15]; }
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_80300FF4` in Aero Fighters Assault, 151 insns,
//! score 5 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! declared scalar local reserves a 4-byte stack home slot even when register-allocated.
//! When m2c and earlier repairs leave a parameter-copy local (`arg0_in`/`arg0`), a constant-offset
//! pointer alias (`sp34 = arg0 + 0x1B4`), a two-use vtable load (`temp_v1`), and multiple
//! non-overlapping `void *temp_*` temporaries alongside an undersized `[15]` matrix array,
//! the frame is inflated (`-0x98` instead of `-0x88`). Fixing any one of these in isolation
//! either regresses register allocation or shifts `sp38` to the wrong slot, trapping greedy
//! search at score 5. Combining the safe local eliminations with growing `[15]` -> `[16]` in one
//! child lands directly on `-0x88` with exact spill offsets and score 0.

use std::collections::HashSet;

use super::aero_text::text;
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_frame_local_shrink";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn count_ident(clean: &[char], from: usize, to: usize, ident: &str) -> usize {
    finditer(&re(&format!(r"\b{}\b", ident)), clean, from, to).len()
}

/// Remove redundant `argN_in` -> `argN` parameter copies (when `argN_in` is unused elsewhere).
fn strip_param_in(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0;
    for _ in 0..4 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let head_from = clean[..part.opening]
            .iter()
            .rposition(|&c| c == '\n')
            .unwrap_or(0);
        let mut applied = false;
        for m in finditer(&re(r"\b(arg\d+)_in\b"), clean, head_from, part.opening) {
            let base = text(clean, m[2].unwrap(), m[3].unwrap());
            let pat = re(&format!(
                r"[ \t]*{b}\s*=\s*{b}_in\s*;[ \t]*\n(?:[ \t]*{b}_in\s*=\s*0\s*;[ \t]*\n)?",
                b = base
            ));
            let Some(c) = finditer(&pat, clean, part.opening, part.end)
                .first()
                .cloned()
            else {
                continue;
            };
            let local = re(&format!(
                r"[ \t]*[A-Za-z_][\w \t]*\*[ \t]*{b}\s*;[ \t]*\n|[ \t]*[A-Za-z_][\w \t]+[ \t]+{b}\s*;[ \t]*\n",
                b = base
            ));
            let Some(l) = finditer(&local, clean, part.opening, c[0].unwrap())
                .first()
                .cloned()
            else {
                continue;
            };
            let in_name = format!("{base}_in");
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
            count += 1;
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    (cur, count)
}

/// Check whether `ident` is ever assigned (LHS of `=` / `+=` / etc. or `++`/`--`) in `clean[from..to]`.
fn is_assigned(clean: &[char], from: usize, to: usize, ident: &str) -> bool {
    let assign_re = re(&format!(
        r"\b{v}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{v}\b",
        v = ident
    ));
    !finditer(&assign_re, clean, from, to).is_empty()
}

/// Inline a single-assignment pointer-offset alias `p = (base + CONST);` or `p = base + CONST;`
/// when `base` is never reassigned in the function and `p` is not address-taken.
fn inline_addr_aliases(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0;
    for _ in 0..6 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*(?:void|u8|s8|char|s32|u32)\s*\*\s*([A-Za-z_]\w*)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&var)) {
                continue;
            }
            let assign_re = re(&format!(
                r"[ \t]*{v}\s*=\s*\(?\s*([A-Za-z_]\w*)\s*\+\s*(0x[0-9A-Fa-f]+|\d+)\s*\)?\s*;[ \t]*\n",
                v = var
            ));
            let assigns = finditer(&assign_re, clean, d[1].unwrap(), part.end);
            if assigns.len() != 1 {
                continue;
            }
            // Ensure no other assignment to `var` exists in the function.
            let any_assign = re(&format!(r"\b{v}\s*=(?!=)", v = var));
            if finditer(&any_assign, clean, d[1].unwrap(), part.end).len() != 1 {
                continue;
            }
            let a = &assigns[0];
            let base = text(clean, a[2].unwrap(), a[3].unwrap());
            let off = text(clean, a[4].unwrap(), a[5].unwrap());
            if base == var || is_assigned(clean, part.opening, part.end, &base) {
                continue;
            }
            let use_re = re(&format!(r"\b{v}\b", v = var));
            let uses = finditer(&use_re, clean, a[1].unwrap(), part.end);
            if uses.is_empty() {
                continue;
            }
            // Also verify no use before assignment (between decl and assignment).
            if !finditer(&use_re, clean, d[1].unwrap(), a[0].unwrap()).is_empty() {
                continue;
            }
            let repl = format!("({base} + {off})");
            let mut edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (a[0].unwrap(), a[1].unwrap(), vec![]),
            ];
            for u in uses {
                edits.push((u[0].unwrap(), u[1].unwrap(), cs(&repl)));
            }
            cur = edit(&cur, &edits);
            count += 1;
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    (cur, count)
}

/// Inline a single-assignment pointer local `v = expr;` whose only reads are on the immediately
/// following statement (e.g. vtable pointer load `temp_v1 = (*(s32 **)((s8 *)temp_v0 + 0xD8));`
/// followed by an indirect call using `temp_v1`).
fn inline_next_stmt_temps(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0;
    for _ in 0..6 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let decl_re = re(r"[ \t]*(?:void|u8|s8|s32|u32)\s*\*\s*(temp_[A-Za-z0-9_]+)\s*;[ \t]*\n");
        let mut applied = false;
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            let var = text(clean, d[2].unwrap(), d[3].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&var)) {
                continue;
            }
            let any_assign = re(&format!(r"\b{v}\s*=(?!=)", v = var));
            let all_assigns = finditer(&any_assign, clean, d[1].unwrap(), part.end);
            if all_assigns.len() != 1 {
                continue;
            }
            let assign_re = re(&format!(r"[ \t]*{v}\s*=\s*([^;\n]+);[ \t]*\n", v = var));
            let Some(a) = finditer(&assign_re, clean, d[1].unwrap(), part.end)
                .first()
                .cloned()
            else {
                continue;
            };
            let rhs = text(&cur, a[2].unwrap(), a[3].unwrap()).trim().to_string();
            // Require a pure pointer deref / load expression (no calls, no commas, no assignments).
            if rhs.is_empty()
                || rhs.contains(',')
                || rhs.contains('=')
                || !rhs.contains('*')
                || !finditer(&re(r"\b[A-Za-z_]\w*\s*\("), &cs(&rhs), 0, rhs.len()).is_empty()
            {
                continue;
            }
            // Find the end of the immediately following statement (next ';').
            let stmt_start = a[1].unwrap();
            let Some(rel_semi) = clean[stmt_start..part.end].iter().position(|&c| c == ';') else {
                continue;
            };
            let stmt_end = stmt_start + rel_semi + 1;
            // Reject if there is a brace or control-flow keyword before the semicolon.
            let next_slice = text(clean, stmt_start, stmt_end);
            if next_slice.contains('{') || next_slice.contains('}') {
                continue;
            }
            let use_re = re(&format!(r"\b{v}\b", v = var));
            if !finditer(&use_re, clean, d[1].unwrap(), a[0].unwrap()).is_empty() {
                continue;
            }
            let uses_in_next = finditer(&use_re, clean, stmt_start, stmt_end);
            if uses_in_next.is_empty() || uses_in_next.len() > 3 {
                continue;
            }
            // Must not be used after the next statement.
            if !finditer(&use_re, clean, stmt_end, part.end).is_empty() {
                continue;
            }
            let wrapped = if rhs.starts_with('(') && rhs.ends_with(')') {
                rhs
            } else {
                format!("({rhs})")
            };
            let mut edits = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (a[0].unwrap(), a[1].unwrap(), vec![]),
            ];
            for u in uses_in_next {
                edits.push((u[0].unwrap(), u[1].unwrap(), cs(&wrapped)));
            }
            cur = edit(&cur, &edits);
            count += 1;
            applied = true;
            break;
        }
        if !applied {
            break;
        }
    }
    (cur, count)
}

#[derive(Clone, Debug)]
struct PtrTemp {
    decl_start: usize,
    decl_end: usize,
    ty: String,
    name: String,
    first_use: usize,
    last_use: usize,
    arm: usize,
}

/// Compute which `case ...:` / `default:` arm index each offset belongs to (0 before any case).
fn arm_at(clean: &[char], from: usize, pos: usize) -> usize {
    let case_re = re(r"\b(?:case\s+[^:]+|default)\s*:");
    finditer(&case_re, clean, from, pos).len()
}

/// Merge strictly non-overlapping `void *` pointer temporaries into an earlier pointer temporary.
/// When `same_arm_only` is true, only merges temporaries that live inside the same `case` arm.
fn merge_non_overlapping_ptr_temps(
    src: &[char],
    name: &[char],
    same_arm_only: bool,
) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0;
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        // Only match top-level declarations before the first switch/if/for/while/do or assignment
        // by stopping at the first non-blank, non-decl line? Simpler: match pointer decls of `temp_*`
        // (and `sp*` when `!same_arm_only`) inside the function body before the first `case` or `if`.
        let decl_re = re(r"[ \t]*(void|u8|s8)\s*\*\s*(temp_[A-Za-z0-9_]+|sp[0-9A-Fa-f]+)\s*;[ \t]*\n");
        let mut temps: Vec<PtrTemp> = Vec::new();
        for d in finditer(&decl_re, clean, part.opening, part.end) {
            // Only function-level declarations (before any `case`).
            if arm_at(clean, part.opening, d[0].unwrap()) > 0 {
                continue;
            }
            let ty = text(clean, d[2].unwrap(), d[3].unwrap());
            let vname = text(clean, d[4].unwrap(), d[5].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&vname)) {
                continue;
            }
            let use_re = re(&format!(r"\b{v}\b", v = vname));
            let uses = finditer(&use_re, clean, d[1].unwrap(), part.end);
            if uses.is_empty() {
                continue;
            }
            let first = uses.first().unwrap()[0].unwrap();
            let last = uses.last().unwrap()[1].unwrap();
            let first_arm = arm_at(clean, part.opening, first);
            let last_arm = arm_at(clean, part.opening, last);
            if first_arm != last_arm {
                continue;
            }
            temps.push(PtrTemp {
                decl_start: d[0].unwrap(),
                decl_end: d[1].unwrap(),
                ty,
                name: vname,
                first_use: first,
                last_use: last,
                arm: first_arm,
            });
        }
        // Sort by first_use so we merge later temps into earlier ones.
        temps.sort_by_key(|t| t.first_use);

        let mut merged = false;
        'outer: for i in 0..temps.len() {
            for j in (i + 1)..temps.len() {
                let a = &temps[i];
                let b = &temps[j];
                // Must be strictly non-overlapping.
                if b.first_use <= a.last_use {
                    continue;
                }
                if same_arm_only && a.arm != b.arm {
                    continue;
                }
                // Only merge `void *` into `void *` or `u8 *` (or identical pointer types) so
                // pointer arithmetic on `u8 *` is never broken by turning it into `void *`.
                if b.ty != "void" && b.ty != a.ty {
                    continue;
                }
                // When `same_arm_only`, only merge `temp_*` into `temp_*`.
                if same_arm_only
                    && (!a.name.starts_with("temp_") || !b.name.starts_with("temp_"))
                {
                    continue;
                }
                let use_re = re(&format!(r"\b{v}\b", v = b.name));
                let uses = finditer(&use_re, clean, b.decl_end, part.end);
                let mut edits = vec![(b.decl_start, b.decl_end, vec![])];
                for u in uses {
                    edits.push((u[0].unwrap(), u[1].unwrap(), cs(&a.name)));
                }
                cur = edit(&cur, &edits);
                count += 1;
                merged = true;
                break 'outer;
            }
        }
        if !merged {
            break;
        }
    }
    (cur, count)
}

/// Grow any local 1-D 4-byte-element array declaration `T name[N];` (function or inner block scope)
/// where `N` is 3, 7, 11, or 15 to `N + 1`, preserving `T`.
fn grow_undersized_arrays(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let Some(part) = view(src, name) else {
        return (src.to_vec(), 0);
    };
    let clean = &part.clean;
    let arr_re =
        re(r"\b(?:s32|u32|f32|int|float)\s+[A-Za-z_]\w*\s*\[\s*(3|7|11|15|0x[37BbFf])\s*\]\s*;");
    let mut edits = Vec::new();
    for m in finditer(&arr_re, clean, part.opening, part.end) {
        let n_start = m[2].unwrap();
        let n_end = m[3].unwrap();
        let n_str = text(clean, n_start, n_end);
        let n_val = if let Some(hex) = n_str.strip_prefix("0x") {
            usize::from_str_radix(hex, 16).ok()
        } else {
            n_str.parse::<usize>().ok()
        };
        if let Some(n) = n_val {
            edits.push((n_start, n_end, cs(&(n + 1).to_string())));
        }
    }
    if edits.is_empty() {
        return (src.to_vec(), 0);
    }
    let count = edits.len();
    (edit(src, &edits), count)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if view(source, name).is_none() {
        return vec![];
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    seen.insert(source.to_vec());

    let mut push = |cand: Vec<char>, total_changes: usize| {
        if total_changes >= 2 && out.len() < LIMIT && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // Base reductions: param copy + next-stmt temp inline.
    let (s_param, c_param) = strip_param_in(source, name);
    let (s_next, c_next) = inline_next_stmt_temps(&s_param, name);
    let (s_alias, c_alias) = inline_addr_aliases(&s_next, name);

    // 1. Combined: param + next-stmt + addr-alias + same-arm ptr merge + grow array.
    let (s_same, c_same) = merge_non_overlapping_ptr_temps(&s_alias, name, true);
    let (s_same_grow, c_grow1) = grow_undersized_arrays(&s_same, name);
    if c_grow1 > 0 {
        push(s_same_grow, c_param + c_next + c_alias + c_same + c_grow1);
    }
    // 2. Same without array grow.
    push(s_same, c_param + c_next + c_alias + c_same);

    // 3. Combined with cross-arm ptr merge (+ grow array, and without).
    let (s_all, c_all) = merge_non_overlapping_ptr_temps(&s_alias, name, false);
    let (s_all_grow, c_grow2) = grow_undersized_arrays(&s_all, name);
    if c_grow2 > 0 {
        push(s_all_grow, c_param + c_next + c_alias + c_all + c_grow2);
    }
    push(s_all, c_param + c_next + c_alias + c_all);

    // 4. Keeping addr-alias (in case addr-alias is needed as a spill slot) + cross-arm ptr merge.
    let (s_keep_alias_all, c_ka_all) = merge_non_overlapping_ptr_temps(&s_next, name, false);
    let (s_ka_grow, c_grow3) = grow_undersized_arrays(&s_keep_alias_all, name);
    if c_grow3 > 0 {
        push(s_ka_grow, c_param + c_next + c_ka_all + c_grow3);
    }
    push(s_keep_alias_all, c_param + c_next + c_ka_all);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_frame_local_shrink.variants" => {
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
    fn shrinks_ido_switch_frame_and_grows_inner_matrix_array() {
        let src = "\
void func_80300FF4(u8 *arg0_in, s32 arg1, f32 arg2) {
    u8 *arg0;
    f32 staged_value;
    void *sp34;
    void *temp_a0_2;
    u8 *temp_v0;
    void *temp_v0_2;
    void *temp_v0_3;
    void *temp_v1;
    arg0 = arg0_in;

    switch (*(s16 *)(arg0 + 0x78)) {
        f32 temp;
    case 1:
        sp34 = (arg0 + 0x1B4);
        func_A(sp34, 0);
        temp_v0 = func_B(sp34);
        temp_v1 = (*(s32 **)((s8 *)temp_v0 + 0xD8));
        (*(s32 (**)(void *, s32))((s8 *)temp_v1 + 0x9C))((*(s16 *)((s8 *)temp_v1 + 0x98)) + temp_v0, 0x43480000);
        func_C(*(s32 **)(arg0 + 0x14), sp34);
        temp_a0_2 = (*(s32 **)((s8 *)arg0 + 0x14));
        temp = *(f32 *)((s8 *)temp_a0_2 + 0x32AC);
        staged_value = temp;
        staged_value += 120.0f;
        func_D(temp_a0_2, staged_value);
        temp_v0_2 = func_E(*(s32 **)(arg0 + 0x14), 1);
        func_F(temp_v0_2);
        break;
    case 2:
        if (*(f32 *)(arg0 + 0x74) >= 29.0f) {
            s32 sp38[15];
            math_mtx4Identity(sp38);
            do { { temp_v0_3 = (*(s32 **)((s8 *)arg0 + 0x134)); } } while (0);
            (*(s32 (**)(void *, f32))((s8 *)temp_v0_3 + 0x1C))((*(s16 *)((s8 *)temp_v0_3 + 0x18)) + arg0 + 0x84, 0.0f);
            copy_matrix(arg0 + 0x88, sp38);
        }
        break;
    }
}
";
        let res = variants(&cs(src), &cs("func_80300FF4"));
        assert!(!res.is_empty(), "expected combined shrink variants");
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let first: String = res[0].1.iter().collect();
        assert!(first.contains("void func_80300FF4(u8 *arg0, s32 arg1, f32 arg2)"));
        assert!(!first.contains("arg0_in"));
        assert!(!first.contains("void *sp34;"));
        assert!(!first.contains("void *temp_v1;"));
        assert!(!first.contains("void *temp_a0_2;"));
        assert!(!first.contains("void *temp_v0_2;"));
        assert!(first.contains("void *temp_v0_3;"));
        assert!(first.contains("s32 sp38[16];"));
        assert!(first.contains("func_A((arg0 + 0x1B4), 0);"));
    }

    #[test]
    fn skips_function_with_no_redundant_locals() {
        let src = "\
void f(u8 *arg0) {
    s32 sp38[16];
    g(arg0, sp38);
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
