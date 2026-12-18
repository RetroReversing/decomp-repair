//! Rust-only repair: retype a masked byte count local (`s32 c = call(); ... c & 0xFF`) to `u8`
//! and fold its guarded `do { ... } while (i != cnt)` loop (with optional strength-reduced
//! byte-offset induction variable) back into `if (c != 0) { for (i = 0; i < c; i++) { ... } }`.
//!
//! Under IDO 7.1 `-O2`, when a callee returns `s32` (or is prototyped `s32`) and its result is
//! stored into a `u8` local `c`, tested with `if (c != 0)`, and used as the bound of a counted
//! `for (i = 0; i < c; i++)` loop indexing `base[i]`, IDO emits:
//! - `andi $v1, $v0, 0xFF; beqz $v1, end` for `if (c != 0)`,
//! - `andi $a0, $v0, 0xFF` in the `beqz` delay slot followed by `blez $v1, end` for the `for`
//!   entry guard, and
//! - a strength-reduced byte-offset induction variable (`off += sizeof(T)`) alongside `i++`.
//!
//! m2c decompiles that as an `s32` count local masked with `& 0xFF`, nested `if (g != 0)` /
//! `if (g > 0)` guards, a `do { ... *(T *)(base + off) ...; i++; off += S; } while (i != cnt);`
//! loop, and an `s32` `base` local. Changing only the loop to `for` (keeping `s32` + `& 0xFF`)
//! or changing the callee's return type to `u8` regresses the diff; combining the `u8` count
//! local, `for (i = 0; i < c; i++)`, and typed pointer indexing `base[i]` restores the exact
//! delay-slot `andi`, `blez`, and register allocation.
//!
//! Case: a 72-instruction N64 function (`func_802AEE88`, IDO 7.1 `-O2 -mips2 -G 0`):
//! saved best 190 -> 0 in one step.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "masked_byte_count_for_loop",
    families: &["masked_byte_count_for_loop"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "masked_byte_count_for_loop";
const ID: &str = r"[A-Za-z_]\w*";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn matching_brace(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn matching_paren(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn words(t: &[char], name: &str) -> Vec<(usize, usize)> {
    let p = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(name));
    finditer(&re(&p), t, 0, t.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn line_indent(source: &[char], pos: usize) -> String {
    let line_start = source[..pos]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    st(&source[line_start..end])
}

/// Top-level semicolon-terminated statements in `slice` (depth 0 in `{}` and `()`).
/// Returns `(start, end_inclusive_of_semi)` relative to `slice`.
fn top_level_stmts(clean: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut brace = 0i32;
    let mut paren = 0i32;
    let mut start = 0usize;
    for (i, &c) in clean.iter().enumerate() {
        match c {
            '{' => brace += 1,
            '}' => {
                brace -= 1;
                if brace == 0 && paren == 0 {
                    start = i + 1;
                }
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            ';' if brace == 0 && paren == 0 => {
                out.push((start, i + 1));
                start = i + 1;
            }
            _ => {}
        }
    }
    out
}

fn parse_u64(raw: &str) -> Option<u64> {
    let s = raw.trim().trim_end_matches(['u', 'U']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

fn type_stride(ty: &str) -> Option<u64> {
    match ty.trim() {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" | "short" => Some(2),
        "s32" | "u32" | "f32" | "int" => Some(4),
        "s64" | "u64" | "f64" => Some(8),
        _ => None,
    }
}

/// Parse `x = y & 0xFF;` or `x = (u8) y;` (returning `(lhs, src_var)`).
fn parse_byte_mask_assign(stmt: &str) -> Option<(String, String)> {
    let s = stmt.trim().trim_end_matches(';').trim();
    let p_mask = re(&format!(r"^({ID})\s*=\s*({ID})\s*&\s*(0[xX][fF][fF]|255)[uU]?$"));
    let cs_s = cs(s);
    if let Some(m) = finditer(&p_mask, &cs_s, 0, cs_s.len()).first() {
        let lhs = st(&cs_s[m[2].unwrap()..m[3].unwrap()]);
        let rhs = st(&cs_s[m[4].unwrap()..m[5].unwrap()]);
        return Some((lhs, rhs));
    }
    let p_cast = re(&format!(r"^({ID})\s*=\s*\(\s*u8\s*\)\s*({ID})$"));
    if let Some(m) = finditer(&p_cast, &cs_s, 0, cs_s.len()).first() {
        let lhs = st(&cs_s[m[2].unwrap()..m[3].unwrap()]);
        let rhs = st(&cs_s[m[4].unwrap()..m[5].unwrap()]);
        return Some((lhs, rhs));
    }
    None
}

/// Parse `a = b;` (plain variable copy).
fn parse_var_copy(stmt: &str) -> Option<(String, String)> {
    let s = stmt.trim().trim_end_matches(';').trim();
    let p = re(&format!(r"^({ID})\s*=\s*({ID})$"));
    let cs_s = cs(s);
    let m = finditer(&p, &cs_s, 0, cs_s.len()).into_iter().next()?;
    Some((
        st(&cs_s[m[2].unwrap()..m[3].unwrap()]),
        st(&cs_s[m[4].unwrap()..m[5].unwrap()]),
    ))
}

/// Parse zero initialisations like `a = 0;`, `a = b = 0;`.
fn parse_zero_inits(stmt: &str) -> Option<Vec<String>> {
    let s = stmt.trim().trim_end_matches(';').trim();
    let p = re(&format!(r"^((?:{ID}\s*=\s*)+)0[uU]?$"));
    let cs_s = cs(s);
    let m = finditer(&p, &cs_s, 0, cs_s.len()).into_iter().next()?;
    let prefix = st(&cs_s[m[2].unwrap()..m[3].unwrap()]);
    let vars: Vec<String> = prefix
        .split('=')
        .map(|part| part.trim())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_string())
        .collect();
    if vars.is_empty() {
        None
    } else {
        Some(vars)
    }
}

/// Parse an increment by 1: `v++`, `++v`, `v += 1`, `v = v + 1`.
fn parse_inc_by_one(stmt: &str, var: &str) -> bool {
    let s = stmt.trim().trim_end_matches(';').trim();
    let v = regex_escape(var);
    let p = re(&format!(
        r"^(?:{v}\s*\+\+|\+\+\s*{v}|{v}\s*\+=\s*1[uU]?|{v}\s*=\s*{v}\s*\+\s*1[uU]?)$"
    ));
    let cs_s = cs(s);
    !finditer(&p, &cs_s, 0, cs_s.len()).is_empty()
}

/// Parse `off += S;` or `off = off + S;`, returning `(off_var, stride)`.
fn parse_stride_step(stmt: &str) -> Option<(String, u64)> {
    let s = stmt.trim().trim_end_matches(';').trim();
    let cs_s = cs(s);
    let p1 = re(&format!(r"^({ID})\s*\+=\s*(0[xX][0-9A-Fa-f]+|\d+)[uU]?$"));
    if let Some(m) = finditer(&p1, &cs_s, 0, cs_s.len()).first() {
        let var = st(&cs_s[m[2].unwrap()..m[3].unwrap()]);
        let stride = parse_u64(&st(&cs_s[m[4].unwrap()..m[5].unwrap()]))?;
        return Some((var, stride));
    }
    let p2 = re(&format!(
        r"^({ID})\s*=\s*({ID})\s*\+\s*(0[xX][0-9A-Fa-f]+|\d+)[uU]?$"
    ));
    if let Some(m) = finditer(&p2, &cs_s, 0, cs_s.len()).first() {
        let lhs = st(&cs_s[m[2].unwrap()..m[3].unwrap()]);
        let rhs = st(&cs_s[m[4].unwrap()..m[5].unwrap()]);
        if lhs == rhs {
            let stride = parse_u64(&st(&cs_s[m[6].unwrap()..m[7].unwrap()]))?;
            return Some((lhs, stride));
        }
    }
    None
}

/// Find a scalar `s32`/`u32`/`int` declaration of `var` inside `body` (range relative to `source`)
/// and return the `(type_start, type_end)` span to replace with `new_type`.
fn find_scalar_decl(clean: &[char], body_start: usize, body_end: usize, var: &str) -> Option<(usize, usize)> {
    let v = regex_escape(var);
    // Match `s32 var ;` or `s32 var;` (not pointer, not array, not inside a cast/call).
    let p = re(&format!(r"(?<!\w)(s32|u32|int)\s+{v}\s*;"));
    let m = finditer(&p, clean, body_start, body_end).into_iter().next()?;
    let ty_start = m[2].unwrap();
    let ty_end = m[3].unwrap();
    Some((ty_start, ty_end))
}

/// Check if `var` is declared as a plain `s32`/`u32`/`int` (or `void *`) so it can be retyped
/// to `elem_ty *var;`. Returns `(decl_start, decl_end, replacement)` relative to `source`.
fn find_base_retype(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    base: &str,
    elem_ty: &str,
) -> Option<(usize, usize, String)> {
    let b = regex_escape(base);
    let p_int = re(&format!(r"(?<!\w)(s32|u32|int)\s+{b}\s*;"));
    if let Some(m) = finditer(&p_int, clean, body_start, body_end).into_iter().next() {
        return Some((m[0].unwrap(), m[1].unwrap(), format!("{elem_ty} *{base};")));
    }
    let p_vp = re(&format!(r"(?<!\w)void\s*\*\s*{b}\s*;"));
    if let Some(m) = finditer(&p_vp, clean, body_start, body_end).into_iter().next() {
        return Some((m[0].unwrap(), m[1].unwrap(), format!("{elem_ty} *{base};")));
    }
    None
}

/// Check whether `count_var` is safe to retype to `u8`:
/// every occurrence of `count_var` outside its declaration and its single assignment
/// (before the `if`) must be masked with `& 0xFF` or `(u8)`.
fn count_var_safe_to_retype(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    decl_span: (usize, usize),
    count_var: &str,
    if_start: usize,
    if_end: usize,
) -> bool {
    let v = regex_escape(count_var);
    let p_assign = re(&format!(r"(?<!\w){v}\s*="));
    let assigns = finditer(&p_assign, clean, body_start, body_end);
    // Must be assigned at most once, and before the `if`.
    if assigns.len() != 1 || assigns[0][0].unwrap() >= if_start {
        return false;
    }
    let assign_lhs_start = assigns[0][0].unwrap();

    // Must not be read after the `if`.
    if !words(&clean[if_end..body_end], count_var).is_empty() {
        return false;
    }

    // Check every occurrence of `count_var` in `body_start..if_end`.
    let occs = words(&clean[body_start..if_end], count_var);
    let p_mask_after = re(r"^\s*&\s*(0[xX][fF][fF]|255)[uU]?(?!\w)");
    let p_cast_before = re(r"\(\s*u8\s*\)\s*$");
    for (rel_s, rel_e) in occs {
        let abs_s = body_start + rel_s;
        let abs_e = body_start + rel_e;
        // Skip declaration (between decl_span.0 and `;`)
        if abs_s >= decl_span.0 && abs_s <= decl_span.1 + count_var.len() + 4 {
            continue;
        }
        // Skip the single assignment LHS
        if abs_s == assign_lhs_start {
            continue;
        }
        // Otherwise must be masked with `& 0xFF` or `(u8)`.
        let after = &clean[abs_e..if_end];
        let before = &clean[body_start..abs_s];
        let masked_after = !finditer(&p_mask_after, after, 0, after.len()).is_empty();
        let cast_before = !finditer(&p_cast_before, before, 0, before.len()).is_empty();
        if !masked_after && !cast_before {
            return false;
        }
    }
    true
}

/// Apply multiple non-overlapping `(start, end, replacement)` edits to `source`.
fn apply_edits(source: &[char], mut edits: Vec<(usize, usize, String)>) -> Text {
    edits.sort_by_key(|(s, _, _)| *s);
    let mut out = Vec::with_capacity(source.len());
    let mut cursor = 0usize;
    for (s, e, rep) in edits {
        if s < cursor {
            continue;
        }
        out.extend_from_slice(&source[cursor..s]);
        out.extend(cs(&rep));
        cursor = e;
    }
    out.extend_from_slice(&source[cursor..]);
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let body_start = v.opening + 1;
    let body_end = v.end;
    let clean = &v.clean;

    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];

    // Find every `if (...) {` inside the function body.
    let p_if = re(r"(?<!\w)if\s*\(");
    for m in finditer(&p_if, clean, body_start, body_end) {
        if out.len() >= LIMIT {
            break;
        }
        let outer_if_start = m[0].unwrap();
        let open_paren = m[1].unwrap() - 1;
        let Some(close_paren) = matching_paren(clean, open_paren) else {
            continue;
        };
        let cond_raw = st(&clean[open_paren + 1..close_paren]);
        let cond_trim = cond_raw.trim();

        // Outer guard must be `<guard_var> != 0` or `(<count_var> & 0xFF) != 0`.
        let p_cond_var = re(&format!(r"^({ID})\s*!=\s*0[uU]?$"));
        let p_cond_mask = re(&format!(
            r"^\(?\s*({ID})\s*&\s*(0[xX][fF][fF]|255)[uU]?\s*\)?\s*!=\s*0[uU]?$"
        ));
        let cs_cond = cs(cond_trim);
        let (guard_var_opt, direct_count_opt) =
            if let Some(cm) = finditer(&p_cond_var, &cs_cond, 0, cs_cond.len()).first() {
                (Some(st(&cs_cond[cm[2].unwrap()..cm[3].unwrap()])), None)
            } else if let Some(cm) = finditer(&p_cond_mask, &cs_cond, 0, cs_cond.len()).first() {
                (None, Some(st(&cs_cond[cm[2].unwrap()..cm[3].unwrap()])))
            } else {
                continue;
            };

        // Skip whitespace to `{`.
        let mut brace_pos = close_paren + 1;
        while brace_pos < body_end && clean[brace_pos].is_whitespace() {
            brace_pos += 1;
        }
        if brace_pos >= body_end || clean[brace_pos] != '{' {
            continue;
        }
        let Some(outer_close) = matching_brace(clean, brace_pos) else {
            continue;
        };

        // Ensure there is no `else` immediately after the outer `if`.
        let mut after_outer = outer_close + 1;
        while after_outer < body_end && clean[after_outer].is_whitespace() {
            after_outer += 1;
        }
        if after_outer + 4 <= body_end
            && st(&clean[after_outer..after_outer + 4]) == "else"
            && (after_outer + 4 == body_end || !clean[after_outer + 4].is_alphanumeric())
        {
            continue;
        }

        // Look at statements immediately preceding `outer_if_start` in the enclosing block
        // to trace `guard_var` back to `count_var & 0xFF`.
        let mut pre_remove_spans: Vec<(usize, usize)> = vec![];
        let count_var: String;
        let mut alias_vars: Vec<String> = vec![];

        if let Some(cvar) = direct_count_opt {
            count_var = cvar;
        } else {
            let gvar = guard_var_opt.clone().unwrap();
            // Find the enclosing `{` before `outer_if_start`.
            let mut enc_open = body_start;
            let mut depth = 0i32;
            for k in (body_start..outer_if_start).rev() {
                if clean[k] == '}' {
                    depth += 1;
                } else if clean[k] == '{' {
                    if depth == 0 {
                        enc_open = k + 1;
                        break;
                    }
                    depth -= 1;
                }
            }
            let pre_stmts = top_level_stmts(&clean[enc_open..outer_if_start]);
            let mut cur_var = gvar.clone();
            let mut found_count: Option<String> = None;
            // Walk up to 2 preceding statements: `temp_a1 = var_s1;` and `var_s1 = temp_v0_2 & 0xFF;`.
            for &(s_rel, e_rel) in pre_stmts.iter().rev().take(3) {
                let s_abs = enc_open + s_rel;
                let e_abs = enc_open + e_rel;
                let stmt_str = st(&clean[s_abs..e_abs]);
                if let Some((lhs, src)) = parse_byte_mask_assign(&stmt_str) {
                    if lhs == cur_var {
                        alias_vars.push(lhs);
                        pre_remove_spans.push((s_abs, e_abs));
                        found_count = Some(src);
                        break;
                    }
                }
                if let Some((lhs, rhs)) = parse_var_copy(&stmt_str) {
                    if lhs == cur_var {
                        alias_vars.push(lhs);
                        pre_remove_spans.push((s_abs, e_abs));
                        cur_var = rhs;
                        continue;
                    }
                }
                break;
            }
            let Some(cvar) = found_count else {
                continue;
            };
            count_var = cvar;
        }

        // Check `count_var` has a scalar `s32`/`u32`/`int` declaration and is safe to retype to `u8`.
        let Some(decl_span) = find_scalar_decl(clean, body_start, body_end, &count_var) else {
            continue;
        };
        if !count_var_safe_to_retype(
            clean,
            body_start,
            body_end,
            decl_span,
            &count_var,
            outer_if_start,
            outer_close + 1,
        ) {
            continue;
        }

        // Check alias_vars are not read after `outer_close + 1`.
        if alias_vars
            .iter()
            .any(|av| !words(&clean[outer_close + 1..body_end], av).is_empty())
        {
            continue;
        }

        // Inside the outer `if { ... }`, expect optional zero-inits / bound-assign, then an inner
        // `if (<guard> > 0) { ... }` (or directly a `do { ... } while`).
        let outer_body_start = brace_pos + 1;
        let outer_body_end = outer_close;

        let mut zeroed_vars: Vec<String> = vec![];
        let mut bound_vars: Vec<String> = vec![];

        // Locate inner `if (... > 0) { ... }` if present.
        let inner_region_start;
        let inner_region_end;

        let inner_ifs = finditer(&p_if, clean, outer_body_start, outer_body_end);
        if let Some(im) = inner_ifs.first() {
            let inner_if_start = im[0].unwrap();
            // Check statements before inner_if_start are only zero-inits or byte-mask bound assigns.
            let pre_inner = top_level_stmts(&clean[outer_body_start..inner_if_start]);
            let mut ok_pre = true;
            for &(sr, er) in &pre_inner {
                let s_str = st(&clean[outer_body_start + sr..outer_body_start + er]);
                if let Some(zs) = parse_zero_inits(&s_str) {
                    zeroed_vars.extend(zs);
                } else if let Some((lhs, src)) = parse_byte_mask_assign(&s_str) {
                    if src == count_var {
                        bound_vars.push(lhs);
                    } else {
                        ok_pre = false;
                        break;
                    }
                } else {
                    ok_pre = false;
                    break;
                }
            }
            if !ok_pre {
                continue;
            }
            let inner_open_p = im[1].unwrap() - 1;
            let Some(inner_close_p) = matching_paren(clean, inner_open_p) else {
                continue;
            };
            let icond = st(&clean[inner_open_p + 1..inner_close_p]);
            let icond_trim = icond.trim();
            // Must be `<guard_var> > 0` or `(<count_var> & 0xFF) > 0` or `0 < <guard_var>`.
            let valid_inner_cond = if let Some(ref gvar) = guard_var_opt {
                let g = regex_escape(gvar);
                let p_gt = re(&format!(r"^(?:{g}\s*>\s*0[uU]?|0[uU]?\s*<\s*{g})$"));
                let cs_ic = cs(icond_trim);
                !finditer(&p_gt, &cs_ic, 0, cs_ic.len()).is_empty()
            } else {
                let c = regex_escape(&count_var);
                let p_gt = re(&format!(
                    r"^\(?\s*{c}\s*&\s*(0[xX][fF][fF]|255)[uU]?\s*\)?\s*>\s*0[uU]?$"
                ));
                let cs_ic = cs(icond_trim);
                !finditer(&p_gt, &cs_ic, 0, cs_ic.len()).is_empty()
            };
            if !valid_inner_cond {
                continue;
            }
            let mut ib = inner_close_p + 1;
            while ib < outer_body_end && clean[ib].is_whitespace() {
                ib += 1;
            }
            if ib >= outer_body_end || clean[ib] != '{' {
                continue;
            }
            let Some(inner_close) = matching_brace(clean, ib) else {
                continue;
            };
            // Nothing after inner_close inside outer_if.
            if !clean[inner_close + 1..outer_body_end]
                .iter()
                .all(|c| c.is_whitespace())
            {
                continue;
            }
            inner_region_start = ib + 1;
            inner_region_end = inner_close;
        } else {
            inner_region_start = outer_body_start;
            inner_region_end = outer_body_end;
        }

        // Inside `inner_region_start..inner_region_end`, find `do { ... } while (...);`.
        let p_do = re(r"(?<!\w)do\s*\{");
        let Some(dm) = finditer(&p_do, clean, inner_region_start, inner_region_end)
            .into_iter()
            .next()
        else {
            continue;
        };
        let do_start = dm[0].unwrap();
        let do_open = dm[1].unwrap() - 1;
        let Some(do_close) = matching_brace(clean, do_open) else {
            continue;
        };

        // Check statements between `inner_region_start` and `do_start`.
        let pre_do = top_level_stmts(&clean[inner_region_start..do_start]);
        let mut ok_pre_do = true;
        for &(sr, er) in &pre_do {
            let s_str = st(&clean[inner_region_start + sr..inner_region_start + er]);
            if let Some(zs) = parse_zero_inits(&s_str) {
                zeroed_vars.extend(zs);
            } else if let Some((lhs, src)) = parse_byte_mask_assign(&s_str) {
                if src == count_var {
                    bound_vars.push(lhs);
                } else {
                    ok_pre_do = false;
                    break;
                }
            } else {
                ok_pre_do = false;
                break;
            }
        }
        if !ok_pre_do {
            continue;
        }

        // Parse `} while (idx != bound);` or `} while (idx < bound);`.
        let p_while = re(r"^\s*while\s*\(");
        let while_tail = &clean[do_close + 1..inner_region_end];
        let Some(wm) = finditer(&p_while, while_tail, 0, while_tail.len())
            .into_iter()
            .next()
        else {
            continue;
        };
        let w_open_p = do_close + 1 + wm[1].unwrap() - 1;
        let Some(w_close_p) = matching_paren(clean, w_open_p) else {
            continue;
        };
        let mut semi = w_close_p + 1;
        while semi < inner_region_end && clean[semi].is_whitespace() {
            semi += 1;
        }
        if semi >= inner_region_end || clean[semi] != ';' {
            continue;
        }
        // Nothing after `;` in `inner_region_end`.
        if !clean[semi + 1..inner_region_end]
            .iter()
            .all(|c| c.is_whitespace())
        {
            continue;
        }

        let wcond = st(&clean[w_open_p + 1..w_close_p]);
        let wcond_trim = wcond.trim();
        let cs_wcond = cs(wcond_trim);
        let p_wcmp = re(&format!(r"^({ID})\s*(?:!=|<)\s*(.+)$"));
        let Some(wcm) = finditer(&p_wcmp, &cs_wcond, 0, cs_wcond.len()).into_iter().next() else {
            continue;
        };
        let idx_var = st(&cs_wcond[wcm[2].unwrap()..wcm[3].unwrap()]);
        let bound_expr = st(&cs_wcond[wcm[4].unwrap()..wcm[5].unwrap()]).trim().to_string();

        // Check `idx_var` was zeroed before the loop.
        if !zeroed_vars.contains(&idx_var) {
            continue;
        }

        // Check `bound_expr` matches `count_var & 0xFF`, `(u8)count_var`, `guard_var`, or a `bound_var`.
        let bound_matches = bound_vars.contains(&bound_expr)
            || guard_var_opt.as_deref() == Some(bound_expr.as_str())
            || {
                let c = regex_escape(&count_var);
                let p_b = re(&format!(
                    r"^(?:\(?\s*{c}\s*&\s*(0[xX][fF][fF]|255)[uU]?\s*\)?|\(\s*u8\s*\)\s*{c}|{c})$"
                ));
                let cs_be = cs(&bound_expr);
                !finditer(&p_b, &cs_be, 0, cs_be.len()).is_empty()
            };
        if !bound_matches {
            continue;
        }

        // Inspect loop body: no `continue`, find `idx_var++` and optional `off_var += S`.
        let do_body_start = do_open + 1;
        let do_body_end = do_close;
        if !words(&clean[do_body_start..do_body_end], "continue").is_empty() {
            continue;
        }

        let body_stmts = top_level_stmts(&clean[do_body_start..do_body_end]);
        let mut inc_span: Option<(usize, usize)> = None;
        let mut off_step: Option<(String, u64, (usize, usize))> = None;

        for &(sr, er) in &body_stmts {
            let s_abs = do_body_start + sr;
            let e_abs = do_body_start + er;
            let s_str = st(&clean[s_abs..e_abs]);
            if parse_inc_by_one(&s_str, &idx_var) {
                if inc_span.is_some() {
                    inc_span = None;
                    break;
                }
                inc_span = Some((sr, er));
            } else if let Some((ov, stride)) = parse_stride_step(&s_str) {
                if ov != idx_var && zeroed_vars.contains(&ov) && matches!(stride, 1 | 2 | 4 | 8) {
                    off_step = Some((ov, stride, (sr, er)));
                }
            }
        }
        let Some(inc_rel) = inc_span else {
            continue;
        };

        // Check `idx_var` is not otherwise modified inside the loop body.
        let idx_re = re(&format!(
            r"(?<!\w){}\s*(?:=[^=]|\+=|-=|\+\+|--)",
            regex_escape(&idx_var)
        ));
        let idx_mods = finditer(&idx_re, clean, do_body_start, do_body_end);
        if idx_mods.len() != 1 {
            continue;
        }

        // If `off_step` is present, check every use of `off_var` in the body is `*(T *)(base + off_var)`
        // (with optional `(u8 *)`/`(s8 *)` cast on `base`) where `sizeof(T) == stride`, and `off_var`
        // is not used after the loop.
        let mut base_retype: Option<(usize, usize, String)> = None;
        let mut body_replacements: Vec<(usize, usize, String)> = vec![];
        let mut drop_off_step = false;

        if let Some((ref off_var, stride, off_rel)) = off_step {
            let off_used_after = !words(&clean[outer_close + 1..body_end], off_var).is_empty();
            if !off_used_after {
                let ov = regex_escape(off_var);
                let p_deref = re(&format!(
                    r"\*\s*\(\s*({ID})\s*\*\s*\)\s*\(\s*(?:\(\s*[su]8\s*\*\s*\)\s*)?({ID})\s*\+\s*{ov}\s*\)"
                ));
                let derefs = finditer(&p_deref, clean, do_body_start, do_body_end);
                let total_off_occs = words(&clean[do_body_start..do_body_end], off_var).len();
                // Expect 1 occurrence in `off_var += stride` plus all `derefs`.
                if !derefs.is_empty() && total_off_occs == derefs.len() + 1 {
                    let mut all_ok = true;
                    let mut chosen_base_ty: Option<(String, String)> = None;
                    for dm2 in &derefs {
                        let ty = st(&clean[dm2[2].unwrap()..dm2[3].unwrap()]);
                        let base = st(&clean[dm2[4].unwrap()..dm2[5].unwrap()]);
                        if type_stride(&ty) != Some(stride) {
                            all_ok = false;
                            break;
                        }
                        if let Some((ref b0, ref t0)) = chosen_base_ty {
                            if b0 != &base || t0 != &ty {
                                all_ok = false;
                                break;
                            }
                        } else {
                            chosen_base_ty = Some((base, ty));
                        }
                    }
                    if all_ok {
                        if let Some((base, ty)) = chosen_base_ty {
                            let retype = find_base_retype(clean, body_start, body_end, &base, &ty);
                            let idx_expr = if retype.is_some() {
                                format!("{base}[{idx_var}]")
                            } else {
                                format!("(({ty} *){base})[{idx_var}]")
                            };
                            for dm2 in &derefs {
                                body_replacements.push((
                                    dm2[0].unwrap() - do_body_start,
                                    dm2[1].unwrap() - do_body_start,
                                    idx_expr.clone(),
                                ));
                            }
                            base_retype = retype;
                            drop_off_step = true;
                            let _ = off_rel;
                        }
                    }
                }
            }
        }

        // Build the new loop body by removing `inc_rel` (and `off_rel` if folded) and applying
        // `body_replacements`.
        let mut body_edits: Vec<(usize, usize, String)> = body_replacements;
        let expand_line = |slice: &[char], s: usize, e: usize| -> (usize, usize) {
            let mut ls = s;
            while ls > 0 && (slice[ls - 1] == ' ' || slice[ls - 1] == '\t') {
                ls -= 1;
            }
            let mut le = e;
            if le < slice.len() && slice[le] == '\r' {
                le += 1;
            }
            if le < slice.len() && slice[le] == '\n' {
                le += 1;
            }
            (ls, le)
        };
        let do_body_slice = &source[do_body_start..do_body_end];
        let (is0, ie0) = expand_line(do_body_slice, inc_rel.0, inc_rel.1);
        body_edits.push((is0, ie0, String::new()));
        if drop_off_step {
            if let Some((_, _, off_rel)) = off_step {
                let (os0, oe0) = expand_line(do_body_slice, off_rel.0, off_rel.1);
                body_edits.push((os0, oe0, String::new()));
            }
        }
        let raw_new_body = st(&apply_edits(do_body_slice, body_edits));

        // Re-indent the body cleanly under the new `for` loop.
        let outer_indent = line_indent(source, outer_if_start);
        let for_indent = format!("{outer_indent}    ");
        let body_indent = format!("{for_indent}    ");
        let non_empty_lines: Vec<&str> = raw_new_body
            .lines()
            .filter(|l| !l.trim().is_empty())
            .collect();
        let min_indent = non_empty_lines
            .iter()
            .map(|l| l.len() - l.trim_start().len())
            .min()
            .unwrap_or(0);
        let mut reindented_body = String::new();
        for line in raw_new_body.lines() {
            if line.trim().is_empty() {
                continue;
            }
            let stripped = if line.len() >= min_indent {
                &line[min_indent..]
            } else {
                line.trim_start()
            };
            reindented_body.push_str(&body_indent);
            reindented_body.push_str(stripped);
            reindented_body.push('\n');
        }

        let new_if = format!(
            "if ({count_var} != 0) {{\n\
             {for_indent}for ({idx_var} = 0; {idx_var} < {count_var}; {idx_var}++) {{\n\
             {reindented_body}\
             {for_indent}}}\n\
             {outer_indent}}}"
        );

        let mut all_edits: Vec<(usize, usize, String)> = vec![
            (decl_span.0, decl_span.1, "u8".to_string()),
            (outer_if_start, outer_close + 1, new_if),
        ];
        if let Some((bs, be, brep)) = base_retype {
            all_edits.push((bs, be, brep));
        }
        for (ps, pe) in pre_remove_spans {
            let (ls, le) = expand_line(source, ps, pe);
            all_edits.push((ls, le, String::new()));
        }

        let cand = apply_edits(source, all_edits);
        if cand != source && !seen.contains(&cand) {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_byte_count_for_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FUNC_802AEE88_BEST: &str = "\
s32 func_80211B08(s32, f32, f32, void *);
s32 func_802129F4(s32, s32, f32, f32, void *, void *);
s32 func_80231A24();
s32 func_80308728();
extern char D_803265D0[];

f32 func_802AEE88(void *arg0, f32 arg1, f32 arg2) {
    s32 temp_v0_2 ; s32 temp_v0 ;
    f32 sp74;
    s32 var_s0 ; 
    s32 sp6C;
    s32 var_s1;
    s32 cnt;
    f32 var_fs0;
    s32 sp5C;

    { s32 temp_a1 ; temp_a1 = *(s32 *)((s8 *)arg0 + 0x65FC);
    var_fs0 = 0.0f;
    if (temp_a1 == 0) {
        func_80231A24(D_803265D0);
        return 0.0f;
    }
    temp_v0 = func_80308728(temp_a1);
    if (temp_v0 != -1) {
        temp_v0_2 = func_80211B08(temp_v0, arg1, arg2, &sp6C);
        var_s1 = temp_v0_2 & 0xFF;
    temp_a1 = var_s1;
        if (temp_a1 != 0) {
            var_s1 = var_s0 = 0;
            if (temp_a1 > 0) {
                cnt = temp_v0_2 & 0xFF;
                do {
                    func_802129F4(temp_v0, *(s32 *)(sp6C + var_s0), arg1, arg2, &sp74, &sp5C);
                    var_s1++;
                    if (var_fs0 < sp74) {
                        var_fs0 = sp74;
                    }
                    var_s0 += 4;
                } while (var_s1 != cnt);
            }
        }
    }
    return var_fs0;
} }
";

    #[test]
    fn rewrites_func_802aee88_shape() {
        let got = variants(&cs(FUNC_802AEE88_BEST), &cs("func_802AEE88"));
        assert_eq!(got.len(), 1);
        assert_eq!(st(&got[0].0), FAMILY);
        let out = st(&got[0].1);
        assert!(out.contains("u8 temp_v0_2"), "{out}");
        assert!(out.contains("s32 *sp6C;"), "{out}");
        assert!(out.contains("if (temp_v0_2 != 0) {"), "{out}");
        assert!(
            out.contains("for (var_s1 = 0; var_s1 < temp_v0_2; var_s1++) {"),
            "{out}"
        );
        assert!(out.contains("sp6C[var_s1]"), "{out}");
        assert!(!out.contains("temp_v0_2 & 0xFF"), "{out}");
        assert!(!out.contains("var_s0 += 4"), "{out}");
        assert!(!out.contains("} while"), "{out}");
    }

    #[test]
    fn rewrites_without_stride_offset() {
        let src = "\
void g(s32 a) {
    s32 raw;
    s32 n;
    s32 i;
    raw = get_count(a);
    n = raw & 0xFF;
    if (n != 0) {
        if (n > 0) {
            i = 0;
            do {
                tick(i);
                i++;
            } while (i != n);
        }
    }
}
";
        let got = variants(&cs(src), &cs("g"));
        assert_eq!(got.len(), 1);
        let out = st(&got[0].1);
        assert!(out.contains("u8 raw;"), "{out}");
        assert!(out.contains("if (raw != 0) {"), "{out}");
        assert!(out.contains("for (i = 0; i < raw; i++) {"), "{out}");
        assert!(!out.contains("raw & 0xFF"), "{out}");
    }

    #[test]
    fn skips_when_count_used_unmasked_or_has_continue() {
        let unmasked = "\
s32 h(s32 a) {
    s32 raw;
    s32 n;
    s32 i;
    raw = get_count(a);
    n = raw & 0xFF;
    if (n != 0) {
        i = 0;
        do {
            tick(i);
            i++;
        } while (i != n);
    }
    return raw;
}
";
        assert!(variants(&cs(unmasked), &cs("h")).is_empty());

        let has_continue = "\
void k(s32 a) {
    s32 raw;
    s32 n;
    s32 i;
    raw = get_count(a);
    n = raw & 0xFF;
    if (n != 0) {
        i = 0;
        do {
            if (skip(i)) continue;
            i++;
        } while (i != n);
    }
}
";
        assert!(variants(&cs(has_continue), &cs("k")).is_empty());
    }
}
