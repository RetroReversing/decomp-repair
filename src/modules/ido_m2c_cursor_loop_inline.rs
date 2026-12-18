//! Rust-only repair: clean up IDO `-O2` m2c drafts with stepped-cursor `do-while` loops,
//! boolean `1/0` temporaries, redundant `temp_*` locals, and duplicate call arguments.
//!
//! ```text
//! void f(u8 *arg0) {                           void f(u8 *arg0) {
//!     s32 var_v0; s32 var_s1;                      s32 sp4C; f32 sp48; s32 var_s1;
//!     u8 *var_s0; void *temp_a1; ...               if ((D == 0xC) ? 1 : 0) {
//!     if (D == 0xC) { var_v0 = 1; }                    ...
//!     else { var_v0 = 0; }                             for (var_s1 = 0; var_s1 < count; var_s1++) {
//!     if (var_v0 != 0) {                      ->           if (((void **)(arg0 + 0x6CE0))[var_s1] != NULL
//!         var_s1 = 0; var_s0 = arg0;                           && fn(((void **)(arg0 + 0x6CE0))[var_s1]) != 0)
//!         if (count > 0) {                                     ...
//!             do { ... var_s1 += 1; var_s0 += 4;       }
//!             } while (var_s1 < count);                ...
//!             var_s1 = 0;                          }
//!         }                                    }
//!     }
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, `func_802AD0C8` in Aero Fighters Assault, 264 insns,
//! score 202 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! declared scalar local reserves a 4-byte stack home slot even when register-allocated, and
//! m2c's stepped-cursor `do-while` loops (`var_s0 += 4`) plus `if/else` bool locals (`var_v0`)
//! and single-assignment `temp_*` locals inflate the stack frame (`-0xa8` vs `-0x50`) while
//! also preventing IDO's scheduler from hoisting pre-loop call argument setup across `bltz`.
//! Furthermore, when MIPS target assembly loads a pointer into `$a1` and copies `move $a0, $a1`
//! in a `jal` delay slot, m2c guesses a duplicate second argument `fn(x, x)` which swaps `$a0`/`$a1`.
//! Fixing these one at a time regresses intermediate scores (e.g. dropping `var_s0` alone or
//! inlining only some temps leaves an oversized frame or breaks `move $s0, $s2` ordering).
//! Combining them in one child lands directly on score 0.

use std::collections::HashSet;

use super::aero_text::text;
use super::integer_repair_support::{address_taken, edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_m2c_cursor_loop_inline";
const LIMIT: usize = 6;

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

fn find_matching_paren(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open) != Some(&'(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn find_matching_brace(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open) != Some(&'{') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &c) in chars.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn split_top_level_args(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                out.push(s[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start <= s.len() {
        out.push(s[start..].trim().to_string());
    }
    out
}

/// Remove the declaration line for a scalar/pointer local `var` in `clean[opening..end]`.
fn find_local_decl(clean: &[char], opening: usize, end: usize, var: &str) -> Option<(usize, usize, String)> {
    let pat = re(&format!(
        r"[ \t]*([A-Za-z_][\w \t]*\*[ \t]*|[A-Za-z_][\w \t]+[ \t]+){v}\s*;[ \t]*\n",
        v = var
    ));
    for m in finditer(&pat, clean, opening, end) {
        let ty = text(clean, m[2].unwrap(), m[3].unwrap()).trim().to_string();
        if ty.starts_with("return") || ty.starts_with("goto") || ty.starts_with("else") {
            continue;
        }
        return Some((m[0].unwrap(), m[1].unwrap(), ty));
    }
    None
}

/// Step 1: Collapse m2c bool locals:
/// `if (COND) { v = 1; } else { v = 0; } if (v != 0)` -> `if ((COND) ? 1 : 0)`.
fn collapse_bool_locals(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0usize;
    let pat = re(
        r"([ \t]*)if\s*\(([^\n]+)\)\s*\{\s*\n[ \t]*([A-Za-z_]\w*)\s*=\s*1\s*;\s*\n[ \t]*\}\s*else\s*\{\s*\n[ \t]*([A-Za-z_]\w*)\s*=\s*0\s*;\s*\n[ \t]*\}\s*\n[ \t]*if\s*\(\s*([A-Za-z_]\w*)\s*!=\s*0\s*\)",
    );
    for _ in 0..8 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut applied = false;
        for m in finditer(&pat, clean, part.opening, part.end) {
            let v1 = text(clean, m[6].unwrap(), m[7].unwrap());
            let v2 = text(clean, m[8].unwrap(), m[9].unwrap());
            let v3 = text(clean, m[10].unwrap(), m[11].unwrap());
            if v1 != v2 || v1 != v3 {
                continue;
            }
            let Some((ds, de, _)) = find_local_decl(clean, part.opening, m[0].unwrap(), &v1) else {
                continue;
            };
            // Declaration + 3 occurrences inside this pattern = 4 total.
            if count_ident(clean, part.opening, part.end, &v1) != 4 {
                continue;
            }
            let indent = text(&cur, m[2].unwrap(), m[3].unwrap());
            let cond = text(&cur, m[4].unwrap(), m[5].unwrap()).trim().to_string();
            let repl = format!("{indent}if (({cond}) ? 1 : 0)");
            cur = edit(&cur, &[(ds, de, vec![]), (m[0].unwrap(), m[1].unwrap(), cs(&repl))]);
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

fn rewrite_cursor_field_reads(body: &str, cursor: &str, base: &str, counter: &str) -> Option<String> {
    let chars = cs(body);
    let pat = re(&format!(r"\bM2C_FIELD\s*\(\s*{}\s*,", cursor));
    let mut edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
    let mut replaced_any = false;

    for m in finditer(&pat, &chars, 0, chars.len()) {
        let open_paren = chars[m[0].unwrap()..m[1].unwrap()]
            .iter()
            .position(|&c| c == '(')?
            + m[0].unwrap();
        let close_paren = find_matching_paren(&chars, open_paren)?;
        let inner: String = chars[open_paren + 1..close_paren].iter().collect();
        let args = split_top_level_args(&inner);
        if args.len() != 3 || args[0] != cursor {
            return None;
        }
        let ptr_ty = args[1].as_str();
        let off = args[2].as_str();
        let cast_ty = match ptr_ty {
            "M2C_UNK **" | "void **" => "void **",
            "u8 **" => "u8 **",
            "s8 **" => "s8 **",
            "s32 *" => "s32 *",
            "u32 *" => "u32 *",
            "f32 *" => "f32 *",
            _ => return None,
        };
        let repl = format!("(({cast_ty})({base} + {off}))[{counter}]");
        edits.push((m[0].unwrap(), close_paren + 1, cs(&repl)));
        replaced_any = true;
    }

    if !replaced_any {
        return None;
    }
    let next = edit(&chars, &edits);
    let next_str: String = next.iter().collect();
    // Ensure no remaining occurrences of `cursor` in the rewritten body.
    if count_ident(&next, 0, next.len(), cursor) != 0 {
        return None;
    }
    Some(next_str)
}

/// Step 2: Convert m2c stepped-cursor `do-while` loops into indexed `for` loops.
fn convert_cursor_do_loops(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0usize;
    let head_re = re(
        r"(?:[ \t]*([A-Za-z_]\w*)\s*=\s*0\s*;\s*\n)?([ \t]*)([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;\s*\n[ \t]*if\s*\(([^\n]+?)\s*>\s*0\)\s*\{\s*\n[ \t]*do\s*\{",
    );
    let tail_re = re(
        r"([A-Za-z_]\w*)\s*\+=\s*1\s*;\s*\n[ \t]*([A-Za-z_]\w*)\s*\+=\s*4\s*;\s*\n[ \t]*\}\s*while\s*\(\s*([A-Za-z_]\w*)\s*<\s*([^\n]+?)\s*\)\s*;\s*\n(?:[ \t]*([A-Za-z_]\w*)\s*=\s*0\s*;\s*\n)?[ \t]*\}",
    );

    for _ in 0..12 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut applied = false;

        for m in finditer(&head_re, clean, part.opening, part.end) {
            let init_cnt = m[2].map(|s| text(clean, s, m[3].unwrap()));
            let indent = text(&cur, m[4].unwrap(), m[5].unwrap());
            let cursor = text(clean, m[6].unwrap(), m[7].unwrap());
            let base = text(clean, m[8].unwrap(), m[9].unwrap());
            let bound = text(&cur, m[10].unwrap(), m[11].unwrap()).trim().to_string();

            if address_taken(&clean[part.opening..part.end], &cs(&cursor)) {
                continue;
            }
            let Some((ds, de, _)) = find_local_decl(clean, part.opening, m[0].unwrap(), &cursor) else {
                continue;
            };

            let do_open = m[1].unwrap() - 1;
            let Some(do_close) = find_matching_brace(clean, do_open) else {
                continue;
            };
            // Find the enclosing `if (...) {` brace.
            let if_open = clean[m[10].unwrap()..do_open]
                .iter()
                .position(|&c| c == '{')
                .map(|p| m[10].unwrap() + p);
            let Some(if_open) = if_open else { continue };
            let Some(if_close) = find_matching_brace(clean, if_open) else {
                continue;
            };

            // Match the tail inside `do_open..=if_close`.
            let Some(tm) = finditer(&tail_re, clean, do_open, if_close + 1).last().cloned() else {
                continue;
            };
            if tm[1].unwrap() != if_close + 1 {
                continue;
            }
            let cnt1 = text(clean, tm[2].unwrap(), tm[3].unwrap());
            let cur_step = text(clean, tm[4].unwrap(), tm[5].unwrap());
            let cnt2 = text(clean, tm[6].unwrap(), tm[7].unwrap());
            let while_bound = text(&cur, tm[8].unwrap(), tm[9].unwrap()).trim().to_string();
            let reset_cnt = tm[10].map(|s| text(clean, s, tm[11].unwrap()));

            if cur_step != cursor || cnt1 != cnt2 || while_bound != bound {
                continue;
            }
            if let Some(ref ic) = init_cnt {
                if ic != &cnt1 {
                    continue;
                }
            }
            if let Some(ref rc) = reset_cnt {
                if rc != &cnt1 {
                    continue;
                }
            }

            // Ensure `cursor` is never used outside its decl and this loop.
            let total_cursor = count_ident(clean, part.opening, part.end, &cursor);
            let inside_cursor = count_ident(clean, m[0].unwrap(), if_close + 1, &cursor);
            if total_cursor != inside_cursor + 1 {
                continue;
            }

            let raw_body: String = cur[do_open + 1..tm[0].unwrap()].iter().collect();
            let Some(rewritten_body) = rewrite_cursor_field_reads(&raw_body, &cursor, &base, &cnt1) else {
                continue;
            };

            // Dedent body by 4 spaces (removing one nesting level from `if { do { ... } }`).
            let mut dedented = String::new();
            for line in rewritten_body.lines() {
                if let Some(stripped) = line.strip_prefix("    ") {
                    dedented.push_str(stripped);
                } else {
                    dedented.push_str(line);
                }
                dedented.push('\n');
            }
            let body_trimmed = dedented.trim_start_matches('\n').trim_end_matches('\n');
            let repl = format!(
                "{indent}for ({cnt1} = 0; {cnt1} < {bound}; {cnt1}++) {{\n{body_trimmed}\n{indent}}}"
            );
            cur = edit(&cur, &[(ds, de, vec![]), (m[0].unwrap(), if_close + 1, cs(&repl))]);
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

fn is_pure_rhs(rhs: &str) -> bool {
    if rhs.contains('=') || rhs.contains("++") || rhs.contains("--") || rhs.contains(';') {
        return false;
    }
    // Reject any function call other than `M2C_FIELD(...)`.
    let chars = cs(rhs);
    for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), &chars, 0, chars.len()) {
        let callee = text(&chars, m[2].unwrap(), m[3].unwrap());
        if callee != "M2C_FIELD" {
            return false;
        }
    }
    true
}

fn is_mutated_in(clean: &[char], from: usize, to: usize, ident: &str) -> bool {
    let pat = re(&format!(
        r"(?:\b{i}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{i}\b)",
        i = ident
    ));
    !finditer(&pat, clean, from, to).is_empty()
}

/// Step 3: Inline single-assignment pure `temp_*` locals.
fn find_matching_open_paren(chars: &[char], close: usize) -> Option<usize> {
    if chars.get(close) != Some(&')') {
        return None;
    }
    let mut depth = 0usize;
    for i in (0..=close).rev() {
        if chars[i] == ')' {
            depth += 1;
        } else if chars[i] == '(' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn replace_ident_in_str(s: &str, ident: &str, repl: &str) -> String {
    let chars = cs(s);
    let mut edits = Vec::new();
    for m in finditer(&re(&format!(r"\b{i}\b", i = ident)), &chars, 0, chars.len()) {
        edits.push((m[0].unwrap(), m[1].unwrap(), cs(repl)));
    }
    edit(&chars, &edits).iter().collect()
}

fn inline_pure_m2c_temps(src: &[char], name: &[char], swap_s16_add: bool) -> (Vec<char>, usize) {
    let mut cur = src.to_vec();
    let mut count = 0usize;
    let decl_re = re(
        r"[ \t]*([A-Za-z_][\w \t]*\*[ \t]*|[A-Za-z_][\w \t]+[ \t]+)(temp_[A-Za-z0-9_]+)\s*;[ \t]*\n",
    );

    for _ in 0..40 {
        let Some(part) = view(&cur, name) else { break };
        let clean = &part.clean;
        let mut applied = false;

        // Collect all temp_* decls; process from bottom to top so inner temps (e.g. temp_v0_2)
        // inline before outer temps (e.g. temp_a1_2).
        let decls = finditer(&decl_re, clean, part.opening, part.end);
        for d in decls.iter().rev() {
            let ty = text(clean, d[2].unwrap(), d[3].unwrap()).trim().to_string();
            let var = text(clean, d[4].unwrap(), d[5].unwrap());
            if address_taken(&clean[part.opening..part.end], &cs(&var)) {
                continue;
            }
            let assign_re = re(&format!(r"[ \t]*{v}\s*=\s*([^;\n]+);\s*\n", v = var));
            let assigns = finditer(&assign_re, clean, d[1].unwrap(), part.end);
            if assigns.len() != 1 {
                continue;
            }
            let a = &assigns[0];
            // Ensure no compound assignment / increment to `var` anywhere else.
            if is_mutated_in(clean, a[1].unwrap(), part.end, &var) {
                continue;
            }
            let mut rhs = text(&cur, a[2].unwrap(), a[3].unwrap()).trim().to_string();
            if !is_pure_rhs(&rhs) {
                continue;
            }

            // Find all uses of `var` after the assignment.
            let uses = finditer(&re(&format!(r"\b{v}\b", v = var)), clean, a[1].unwrap(), part.end);
            if uses.is_empty() {
                continue;
            }
            // Ensure no uses before the assignment (other than the declaration).
            if count_ident(clean, d[1].unwrap(), a[0].unwrap(), &var) != 0 {
                continue;
            }
            let last_use = uses.last().unwrap()[1].unwrap();

            // Check that no variable referenced in `rhs` is mutated between assignment and last use.
            let rhs_chars = cs(&rhs);
            let mut safe = true;
            for idm in finditer(&re(r"\b([A-Za-z_]\w*)\b"), &rhs_chars, 0, rhs_chars.len()) {
                let id = text(&rhs_chars, idm[2].unwrap(), idm[3].unwrap());
                if matches!(
                    id.as_str(),
                    "M2C_FIELD" | "M2C_UNK" | "void" | "u8" | "s8" | "u16" | "s16" | "u32" | "s32" | "f32" | "f64" | "NULL"
                ) {
                    continue;
                }
                if is_mutated_in(clean, a[1].unwrap(), last_use, &id) {
                    safe = false;
                    break;
                }
            }
            if !safe {
                continue;
            }

            // Preserve byte-pointer type when replacing a `u8 *` / `s8 *` temp loaded from `void **` / `M2C_UNK **`.
            let is_byte_ptr = ty == "u8 *" || ty == "s8 *";
            if ty == "u8 *" {
                if rhs.starts_with("((void **)(") {
                    rhs = rhs.replacen("((void **)(", "((u8 **)(", 1);
                } else if rhs.starts_with("((M2C_UNK **)(") {
                    rhs = rhs.replacen("((M2C_UNK **)(", "((u8 **)(", 1);
                }
            } else if ty == "s8 *" {
                if rhs.starts_with("((void **)(") {
                    rhs = rhs.replacen("((void **)(", "((s8 **)(", 1);
                } else if rhs.starts_with("((M2C_UNK **)(") {
                    rhs = rhs.replacen("((M2C_UNK **)(", "((s8 **)(", 1);
                }
            }

            let mut edits: Vec<(usize, usize, Vec<char>)> = vec![
                (d[0].unwrap(), d[1].unwrap(), vec![]),
                (a[0].unwrap(), a[1].unwrap(), vec![]),
            ];

            // Optionally normalize `M2C_FIELD(..., s16 *, OFF) + var` -> `rhs + M2C_FIELD(..., s16 *, OFF)`
            // for byte-pointer temps (vtable `this`-adjuster calls).
            let mut handled_uses: HashSet<usize> = HashSet::new();
            if swap_s16_add && is_byte_ptr {
                for u in &uses {
                    let us = u[0].unwrap();
                    let ue = u[1].unwrap();
                    // Walk backwards over spaces to see if preceded by `+` and `)`.
                    let mut p = us;
                    while p > a[1].unwrap() && cur[p - 1] == ' ' {
                        p -= 1;
                    }
                    if p == a[1].unwrap() || cur[p - 1] != '+' {
                        continue;
                    }
                    p -= 1;
                    while p > a[1].unwrap() && cur[p - 1] == ' ' {
                        p -= 1;
                    }
                    if p == a[1].unwrap() || cur[p - 1] != ')' {
                        continue;
                    }
                    let close = p - 1;
                    let Some(open) = find_matching_open_paren(&cur, close) else {
                        continue;
                    };
                    let prefix = "M2C_FIELD";
                    if open < prefix.len() {
                        continue;
                    }
                    let start = open - prefix.len();
                    let head: String = cur[start..open].iter().collect();
                    if head != prefix {
                        continue;
                    }
                    let s16_expr: String = cur[start..=close].iter().collect();
                    if !s16_expr.contains("s16 *") {
                        continue;
                    }
                    let s16_inlined = replace_ident_in_str(&s16_expr, &var, &rhs);
                    let repl = format!("{rhs} + {s16_inlined}");
                    edits.push((start, ue, cs(&repl)));
                    for u2 in &uses {
                        if u2[0].unwrap() >= start && u2[1].unwrap() <= ue {
                            handled_uses.insert(u2[0].unwrap());
                        }
                    }
                }
            }

            let wrap_rhs = if rhs.contains(' ') && !rhs.starts_with("M2C_FIELD(") && !rhs.starts_with("((") {
                format!("({rhs})")
            } else {
                rhs.clone()
            };

            for u in &uses {
                let us = u[0].unwrap();
                if handled_uses.contains(&us) {
                    continue;
                }
                // Check if `var` is directly inside a call argument `(var)` or `, var)` or `M2C_FIELD(var,`
                // where outer parens are unnecessary.
                let repl = if rhs.contains('+') && us > 0 && cur[us - 1] != '(' && cur[us - 1] != ',' {
                    wrap_rhs.as_str()
                } else {
                    rhs.as_str()
                };
                edits.push((us, u[1].unwrap(), cs(repl)));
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

/// Step 4: Drop duplicate identical 2nd argument on 2-arg prototypes when every call passes `fn(E, E)`.
fn drop_duplicate_second_arg(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let Some(part) = view(src, name) else {
        return (src.to_vec(), 0);
    };
    let clean = &part.clean;
    let proto_re = re(
        r"([ \t]*[A-Za-z_][\w \t]*\*[ \t]*|[ \t]*[A-Za-z_][\w \t]+[ \t]+)([A-Za-z_]\w*)\s*\(([^();\n]+),([^();\n]+)\)\s*;",
    );
    let mut cur = src.to_vec();
    let mut count = 0usize;

    let protos: Vec<(usize, usize, String, String, String)> = finditer(&proto_re, clean, 0, part.opening)
        .into_iter()
        .map(|m| {
            (
                m[0].unwrap(),
                m[1].unwrap(),
                text(src, m[2].unwrap(), m[3].unwrap()),
                text(clean, m[4].unwrap(), m[5].unwrap()),
                text(src, m[6].unwrap(), m[7].unwrap()).trim().to_string(),
            )
        })
        .collect();

    for (_, _, ret_prefix, fn_name, arg1_ty) in protos {
        let Some(p) = view(&cur, name) else { break };
        let cl = &p.clean;
        let call_re = re(&format!(r"\b{f}\s*\(", f = fn_name));
        let mut call_edits: Vec<(usize, usize, Vec<char>)> = Vec::new();
        let mut all_dup = true;
        let mut saw_call = false;

        for cm in finditer(&call_re, cl, p.opening, p.end) {
            let open = cm[1].unwrap() - 1;
            let Some(close) = find_matching_paren(&cur, open) else {
                all_dup = false;
                break;
            };
            let inner: String = cur[open + 1..close].iter().collect();
            let args = split_top_level_args(&inner);
            if args.len() != 2 || args[0] != args[1] || !is_pure_rhs(&args[0]) {
                all_dup = false;
                break;
            }
            saw_call = true;
            call_edits.push((open + 1, close, cs(&args[0])));
        }
        if !saw_call || !all_dup {
            continue;
        }
        // Re-locate prototype in `cur`.
        let p_re = re(&format!(
            r"[ \t]*[A-Za-z_][\w \t]*\*?[ \t]+{f}\s*\([^();\n]+,[^();\n]+\)\s*;",
            f = fn_name
        ));
        if let Some(pm) = finditer(&p_re, cl, 0, p.opening).first() {
            let new_proto = format!("{ret_prefix}{fn_name}({arg1_ty});");
            call_edits.push((pm[0].unwrap(), pm[1].unwrap(), cs(&new_proto)));
            cur = edit(&cur, &call_edits);
            count += 1;
        }
    }
    (cur, count)
}

/// Move `sp*` local declarations above non-`sp*` declarations (IDO lays out earlier locals at higher frame offsets).
fn hoist_sp_decls(src: &[char], name: &[char]) -> (Vec<char>, usize) {
    let Some(part) = view(src, name) else {
        return (src.to_vec(), 0);
    };
    let clean = &part.clean;
    let decl_re = re(r"([ \t]*(?:[A-Za-z_][\w \t]*\*[ \t]*|[A-Za-z_][\w \t]+[ \t]+)([A-Za-z_]\w*)\s*;[ \t]*\n)");
    let mut sp_lines: Vec<String> = Vec::new();
    let mut other_lines: Vec<String> = Vec::new();
    let mut first_start = None;
    let mut last_end = None;
    let mut saw_other_before_sp = false;

    for m in finditer(&decl_re, clean, part.opening + 1, part.end) {
        let s = m[0].unwrap();
        let e = m[1].unwrap();
        let ident = text(clean, m[4].unwrap(), m[5].unwrap());
        // Stop at the first non-declaration statement (if there's a gap with non-whitespace).
        if let Some(prev_e) = last_end {
            let between: String = clean[prev_e..s].iter().collect();
            if !between.trim().is_empty() {
                break;
            }
        } else {
            let before: String = clean[part.opening + 1..s].iter().collect();
            if !before.trim().is_empty() {
                break;
            }
            first_start = Some(s);
        }
        let line = text(src, s, e);
        if ident.starts_with("sp") && ident[2..].chars().all(|c| c.is_ascii_hexdigit()) {
            if !other_lines.is_empty() {
                saw_other_before_sp = true;
            }
            sp_lines.push(line);
        } else {
            other_lines.push(line);
        }
        last_end = Some(e);
    }

    if !saw_other_before_sp {
        return (src.to_vec(), 0);
    }
    let (Some(start), Some(end)) = (first_start, last_end) else {
        return (src.to_vec(), 0);
    };
    let mut repl = String::new();
    for l in sp_lines {
        repl.push_str(&l);
    }
    for l in other_lines {
        repl.push_str(&l);
    }
    (edit(src, &[(start, end, cs(&repl))]), 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if view(source, name).is_none() {
        return Vec::new();
    }

    let (s_bool, c_bool) = collapse_bool_locals(source, name);
    let (s_loop, c_loop) = convert_cursor_do_loops(&s_bool, name);
    // Gate: only fire when at least one stepped-cursor do-while loop was converted.
    if c_loop == 0 {
        return Vec::new();
    }

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    seen.insert(source.to_vec());

    let mut push = |cand: Vec<char>| {
        if out.len() < LIMIT && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Full combined: bool + cursor->for + inline temps (with s16+ptr swap) + drop dup arg + sp* decls first.
    let (s_inline_swap, c_in1) = inline_pure_m2c_temps(&s_loop, name, true);
    let (s_full, c_dup) = drop_duplicate_second_arg(&s_inline_swap, name);
    if c_dup > 0 {
        let (s_full_sp, c_sp) = hoist_sp_decls(&s_full, name);
        if c_sp > 0 {
            push(s_full_sp);
        }
        push(s_full);
    }

    // 2. Without dup-arg drop (with and without sp* hoist).
    if c_in1 > 0 || c_bool > 0 {
        let (s_in_sp, c_sp) = hoist_sp_decls(&s_inline_swap, name);
        if c_sp > 0 {
            push(s_in_sp);
        }
        push(s_inline_swap);
    }

    // 3. Without s16+ptr swap (with dup-arg drop if present).
    let (s_inline_noswap, _) = inline_pure_m2c_temps(&s_loop, name, false);
    if c_dup > 0 {
        let (s_noswap_dup, _) = drop_duplicate_second_arg(&s_inline_noswap, name);
        let (s_noswap_sp, c_sp) = hoist_sp_decls(&s_noswap_dup, name);
        if c_sp > 0 {
            push(s_noswap_sp);
        }
        push(s_noswap_dup);
    }
    push(s_inline_noswap);

    // 4. Cursor loops + bool collapse only (before temp inlining).
    push(s_loop);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_m2c_cursor_loop_inline.variants" => {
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
    fn converts_cursor_loops_inlines_temps_and_drops_dup_arg() {
        let src = "\
typedef s32 M2C_UNK;
#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
s32 func_80320CE0(void *, void *);
extern u8 D_8032AA80;

void func_802AD0C8(u8 *arg0) {
    s32 var_s1;
    s32 var_v0;
    void *temp_a1;
    u8 *temp_a1_2;
    void *temp_v0_2;
    u8 *var_s0;

    if (D_8032AA80 == 0xC) {
        var_v0 = 1;
    } else {
        var_v0 = 0;
    }
    if (var_v0 != 0) {
        var_s1 = 0;
        var_s0 = arg0;
        if ((s32) M2C_FIELD(arg0, u8 *, 0x6D44) > 0) {
            do {
                temp_a1 = M2C_FIELD(var_s0, M2C_UNK **, 0x6CE0);
                if ((temp_a1 != NULL) && (func_80320CE0(temp_a1, temp_a1) != 0)) {
                    temp_a1_2 = M2C_FIELD(var_s0, M2C_UNK **, 0x6CE0);
                    temp_v0_2 = M2C_FIELD(temp_a1_2, M2C_UNK **, 0x7C);
                    M2C_FIELD(temp_v0_2, M2C_UNK (**)(void *, void *), 0x1C)(M2C_FIELD(temp_v0_2, s16 *, 0x18) + temp_a1_2, temp_a1_2);
                }
                var_s1 += 1;
                var_s0 += 4;
            } while (var_s1 < (s32) M2C_FIELD(arg0, u8 *, 0x6D44));
            var_s1 = 0;
        }
    }
}
";
        let res = variants(&cs(src), &cs("func_802AD0C8"));
        assert!(!res.is_empty(), "expected combined variants");
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));

        let first: String = res[0].1.iter().collect();
        assert!(first.contains("s32 func_80320CE0(void *);"));
        assert!(first.contains("if ((D_8032AA80 == 0xC) ? 1 : 0)"));
        assert!(!first.contains("var_v0"));
        assert!(!first.contains("var_s0"));
        assert!(!first.contains("temp_a1"));
        assert!(!first.contains("temp_v0_2"));
        assert!(first.contains("for (var_s1 = 0; var_s1 < (s32) M2C_FIELD(arg0, u8 *, 0x6D44); var_s1++)"));
        assert!(first.contains("func_80320CE0(((void **)(arg0 + 0x6CE0))[var_s1]) != 0"));
        assert!(first.contains("((u8 **)(arg0 + 0x6CE0))[var_s1] + M2C_FIELD("));
    }

    #[test]
    fn skips_function_without_cursor_do_loop() {
        let src = "\
void f(u8 *arg0) {
    s32 i;
    for (i = 0; i < 4; i++) {
        g(arg0 + i);
    }
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(res.is_empty());
    }
}
