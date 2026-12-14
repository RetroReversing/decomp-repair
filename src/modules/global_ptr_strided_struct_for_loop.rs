//! Rust-only repair: `extern u8 *` (or `s8 *` / `char *`) global pointer walked with a fixed
//! struct stride in guarded `do`/`while` loops and indexed by `idx * STRIDE`, rewritten as a
//! typed struct pointer and natural `for` loops.
//!
//! Under IDO 7.1 (`-O2 -mips2`), a selection-sort or table-pass function iterating
//! `for (i = 0; i < count; i++)` over a heap-allocated array of fixed-stride records
//! (`extern Entry *gList;`) is decompiled by m2c (and tuned by search) into `extern u8 *gList;`
//! with byte-stepped cursors (`e = gList; ... e += 0x24;`), companion byte-offset locals
//! (`k = 0; ... e = gList + k; k += 0x24;` or `k = expr * 0;`), guarded `if (count > 0) { do { ... }
//! while (j < count); }` loops, and raw byte-offset dereferences
//! (`*((f32 *)((gList + (idx * 0x24)) + 4))`).
//!
//! Even when every instruction opcode matches, the raw byte-pointer form can stall near 0
//! (e.g. score 35 on `func_80206BE4` in an N64 game, with 7 register-allocation differences in the
//! post-loop element update) because IDO allocates temporary registers differently for the manual
//! cursor/offset variables than for strength-reduced struct indexing. Retyping `gList` to a
//! `STRIDE`-byte struct pointer and rewriting the guarded `do`/`while` cursor loops to natural
//! `for` loops over `gList[idx].f_<off>` reproduces the target byte-identically (35 -> 0) with
//! zero scaffolding.

use super::scaffold_strip::unfence;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_ptr_strided_struct_for_loop",
    families: &["global_ptr_strided_struct_for_loop"],
    needs: &["source", "name"],
    order: 169,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_ptr_strided_struct_for_loop";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_valid_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => chars.all(is_ident),
        _ => false,
    }
}

fn scalar_size(ty: &str) -> Option<usize> {
    match ty.trim() {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" | "int" => Some(4),
        _ => None,
    }
}

fn parse_int(s: &str) -> Option<usize> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<usize>().ok()
    }
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + 1 < t.len() {
                        wraps_all = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps_all && depth == 0 {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

fn find_matching(s: &str, open_idx: usize, open_ch: char, close_ch: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, ch) in s[open_idx..].char_indices() {
        if ch == open_ch {
            depth += 1;
        } else if ch == close_ch {
            depth -= 1;
            if depth == 0 {
                return Some(open_idx + i);
            }
        }
    }
    None
}

fn contains_ident(hay: &str, ident: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = hay[start..].find(ident) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_ident(hay[..abs].chars().next_back().unwrap());
        let after = abs + ident.len();
        let after_ok = after >= hay.len() || !is_ident(hay[after..].chars().next().unwrap());
        if before_ok && after_ok {
            return true;
        }
        start = abs + 1;
    }
    false
}

/// Find `extern u8 *G;` / `extern s8 *G;` / `extern char *G;` declarations.
/// Returns `(byte_start, byte_end, global_name)`.
fn find_extern_byte_ptrs(src: &str) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut pos = 0;
    while let Some(rel) = src[pos..].find("extern") {
        let start = pos + rel;
        let before_ok = start == 0 || !is_ident(src[..start].chars().next_back().unwrap());
        if !before_ok {
            pos = start + 6;
            continue;
        }
        let Some(semi_rel) = src[start..].find(';') else {
            break;
        };
        let end = start + semi_rel + 1;
        let decl = &src[start..end];
        if !decl.contains('\n') {
            let inner = decl
                .trim_start_matches("extern")
                .trim_end_matches(';')
                .trim();
            for base in ["u8", "s8", "char"] {
                if let Some(rest) = inner.strip_prefix(base) {
                    if rest.starts_with(|c: char| c.is_whitespace() || c == '*') {
                        let rest = rest.trim();
                        if let Some(name) = rest.strip_prefix('*') {
                            let name = name.trim();
                            if is_valid_ident(name) {
                                out.push((start, end, name.to_string()));
                            }
                        }
                    }
                }
            }
        }
        pos = end;
    }
    out
}

/// Find the byte range `(open_brace, close_brace_inclusive)` of function `func_name`.
fn find_function_body(src: &str, func_name: &str) -> Option<(usize, usize)> {
    let mut start = 0;
    while let Some(rel) = src[start..].find(func_name) {
        let abs = start + rel;
        let before_ok = abs == 0 || !is_ident(src[..abs].chars().next_back().unwrap());
        let after = abs + func_name.len();
        let after_ok = after >= src.len() || !is_ident(src[after..].chars().next().unwrap());
        if before_ok && after_ok {
            let rest = &src[after..];
            let trimmed_ws = rest.len() - rest.trim_start().len();
            if rest[trimmed_ws..].starts_with('(') {
                let open_p = after + trimmed_ws;
                if let Some(close_p) = find_matching(src, open_p, '(', ')') {
                    let after_p = &src[close_p + 1..];
                    let ws2 = after_p.len() - after_p.trim_start().len();
                    if after_p[ws2..].starts_with('{') {
                        let open_b = close_p + 1 + ws2;
                        if let Some(close_b) = find_matching(src, open_b, '{', '}') {
                            return Some((open_b, close_b));
                        }
                    }
                }
            }
        }
        start = abs + 1;
    }
    None
}

/// Parse an assignment statement `LHS = RHS;` (without braces), returning `(lhs, rhs)`.
fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if s.contains('{') || s.contains('}') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if prev != b'='
                    && prev != b'!'
                    && prev != b'<'
                    && prev != b'>'
                    && prev != b'+'
                    && prev != b'-'
                    && prev != b'*'
                    && prev != b'/'
                    && prev != b'%'
                    && prev != b'&'
                    && prev != b'|'
                    && prev != b'^'
                    && next != b'='
                {
                    return Some((s[..i].trim(), s[i + 1..].trim()));
                }
            }
            _ => {}
        }
    }
    None
}

/// Parse `VAR += CONST;` returning `(var, const_val)`.
fn parse_add_assign_const(stmt: &str) -> Option<(&str, usize)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    let (lhs, rhs) = s.split_once("+=")?;
    let lhs = lhs.trim();
    if !is_valid_ident(lhs) {
        return None;
    }
    let k = parse_int(rhs)?;
    Some((lhs, k))
}

/// Parse `VAR++;` or `++VAR;` or `VAR += 1;` returning `var`.
fn parse_unit_inc(stmt: &str) -> Option<&str> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some(v) = s.strip_suffix("++") {
        let v = v.trim();
        if is_valid_ident(v) {
            return Some(v);
        }
    }
    if let Some(v) = s.strip_prefix("++") {
        let v = v.trim();
        if is_valid_ident(v) {
            return Some(v);
        }
    }
    if let Some((v, k)) = parse_add_assign_const(stmt) {
        if k == 1 {
            return Some(v);
        }
    }
    None
}

/// Check if an RHS is `0` or `<expr> * 0` (used by search scaffolding like `k = gPendingSortOrder[i] * 0;`).
fn is_zero_init_rhs(rhs: &str) -> bool {
    let r = strip_outer_parens(rhs);
    if parse_int(r) == Some(0) {
        return true;
    }
    if let Some((_lhs, tail)) = r.rsplit_once('*') {
        if parse_int(strip_outer_parens(tail)) == Some(0) {
            return true;
        }
    }
    false
}

/// Parse `G + K` where `G` is `global` and `K` is an identifier.
fn parse_global_plus_ident<'a>(rhs: &'a str, global: &str) -> Option<&'a str> {
    let r = strip_outer_parens(rhs);
    let (lhs, tail) = r.split_once('+')?;
    if strip_outer_parens(lhs) == global {
        let id = strip_outer_parens(tail);
        if is_valid_ident(id) {
            return Some(id);
        }
    }
    None
}

/// Parse `G + (IDX * S)` or `G + IDX * S` for a fixed `global` and `stride`, returning `IDX`.
fn parse_global_plus_scaled<'a>(expr: &'a str, global: &str, stride: usize) -> Option<&'a str> {
    let e = strip_outer_parens(expr);
    let mut depth = 0i32;
    let bytes = e.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'+' if depth == 0 => {
                let lhs = strip_outer_parens(&e[..i]);
                let rhs = strip_outer_parens(&e[i + 1..]);
                if lhs == global {
                    if let Some(idx) = parse_scaled_by(rhs, stride) {
                        return Some(idx);
                    }
                }
            }
            _ => {}
        }
    }
    None
}

/// Parse `IDX * S` or `S * IDX` returning `IDX`.
fn parse_scaled_by(expr: &str, stride: usize) -> Option<&str> {
    let e = strip_outer_parens(expr);
    let mut depth = 0i32;
    let bytes = e.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b'*' if depth == 0 => {
                let lhs = strip_outer_parens(&e[..i]);
                let rhs = strip_outer_parens(&e[i + 1..]);
                if parse_int(rhs) == Some(stride) && !lhs.is_empty() {
                    return Some(lhs);
                }
                if parse_int(lhs) == Some(stride) && !rhs.is_empty() {
                    return Some(rhs);
                }
            }
            _ => {}
        }
    }
    None
}

/// Split an address expression into `(base_expr, constant_offset)`.
/// Supports `BASE + OFF` or plain `BASE` (offset 0).
fn split_base_and_offset(expr: &str) -> (&str, usize) {
    let e = strip_outer_parens(expr);
    let mut depth = 0i32;
    let bytes = e.as_bytes();
    for i in (0..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => depth -= 1,
            b'+' if depth == 0 => {
                let rhs = strip_outer_parens(&e[i + 1..]);
                if let Some(off) = parse_int(rhs) {
                    return (strip_outer_parens(&e[..i]), off);
                }
            }
            _ => {}
        }
    }
    (e, 0)
}

/// Infer the unique struct stride (>= 8) used with `global` in `body`.
fn infer_stride_for_global(body: &str, global: &str) -> Option<usize> {
    let mut strides: BTreeSet<usize> = BTreeSet::new();
    let mut cursors: BTreeSet<String> = BTreeSet::new();
    let mut offsets: BTreeSet<String> = BTreeSet::new();

    for line in body.lines() {
        let t = line.trim();
        if let Some((lhs, rhs)) = parse_simple_assign(t) {
            if is_valid_ident(lhs) {
                if strip_outer_parens(rhs) == global {
                    cursors.insert(lhs.to_string());
                } else if let Some(off_var) = parse_global_plus_ident(rhs, global) {
                    cursors.insert(lhs.to_string());
                    offsets.insert(off_var.to_string());
                }
            }
        }
    }

    for line in body.lines() {
        let t = line.trim();
        if let Some((var, step)) = parse_add_assign_const(t) {
            if (cursors.contains(var) || offsets.contains(var)) && step >= 8 {
                strides.insert(step);
            }
        }
    }

    // Also inspect `G + (IDX * S)` expressions.
    let mut pos = 0;
    while let Some(rel) = body[pos..].find(global) {
        let abs = pos + rel;
        let before_ok = abs == 0 || !is_ident(body[..abs].chars().next_back().unwrap());
        let after = abs + global.len();
        let after_ok = after >= body.len() || !is_ident(body[after..].chars().next().unwrap());
        if before_ok && after_ok {
            let rest = body[after..].trim_start();
            if let Some(after_plus) = rest.strip_prefix('+') {
                let after_plus = after_plus.trim_start();
                if after_plus.starts_with('(') {
                    if let Some(close) = find_matching(after_plus, 0, '(', ')') {
                        let inner = strip_outer_parens(&after_plus[..=close]);
                        if let Some((_l, r)) = inner.rsplit_once('*') {
                            if let Some(k) = parse_int(strip_outer_parens(r)) {
                                if k >= 8 {
                                    strides.insert(k);
                                }
                            }
                        }
                    }
                }
            }
        }
        pos = abs + 1;
    }

    if strides.len() == 1 {
        strides.into_iter().next()
    } else {
        None
    }
}

/// Record `(offset, type)` into `fields`, returning `false` on conflict or out-of-bounds.
fn record_field(
    fields: &mut BTreeMap<usize, String>,
    offset: usize,
    ty: &str,
    stride: usize,
) -> bool {
    let Some(sz) = scalar_size(ty) else {
        return false;
    };
    if offset + sz > stride {
        return false;
    }
    if let Some(existing) = fields.get(&offset) {
        return existing == ty;
    }
    fields.insert(offset, ty.to_string());
    true
}

/// Replace dereferences `*((T *) (ADDR))` or `*(T *)(ADDR)` or `M2C_FIELD(ADDR, T *, OFF)`
/// where `ADDR` matches `matcher(addr_expr, extra_off) -> Option<(replacement_base, total_off)>`.
fn rewrite_derefs<F>(
    input: &str,
    stride: usize,
    fields: &mut BTreeMap<usize, String>,
    mut matcher: F,
) -> Option<String>
where
    F: FnMut(&str, usize) -> Option<(String, usize)>,
{
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        // Check `M2C_FIELD(base, T *, off)`
        if input[i..].starts_with("M2C_FIELD(") {
            let open = i + "M2C_FIELD".len();
            if let Some(close) = find_matching(input, open, '(', ')') {
                let inner = &input[open + 1..close];
                let parts = split_top_level_commas(inner);
                if parts.len() == 3 {
                    let base = parts[0].trim();
                    let ty_ptr = parts[1].trim();
                    let off_s = parts[2].trim();
                    if let (Some(ty), Some(off)) = (
                        ty_ptr.strip_suffix('*').map(|s| s.trim()),
                        parse_int(off_s),
                    ) {
                        if scalar_size(ty).is_some() {
                            if let Some((rep_base, total_off)) = matcher(base, off) {
                                if !record_field(fields, total_off, ty, stride) {
                                    return None;
                                }
                                out.push_str(&format!("{rep_base}.f_{total_off}"));
                                i = close + 1;
                                continue;
                            }
                        }
                    }
                }
            }
        }

        // Check `(*((T *) (...)))` or `*((T *) (...))` or `*(T *)(...)`
        if bytes[i] == b'*' {
            let after_star = i + 1;
            let ws = input[after_star..].len() - input[after_star..].trim_start().len();
            let p1 = after_star + ws;
            if p1 < bytes.len() && bytes[p1] == b'(' {
                if let Some(close1) = find_matching(input, p1, '(', ')') {
                    let inner1 = input[p1 + 1..close1].trim();
                    // Form A: `*((T *) (ADDR))` where inner1 starts with `(T *)`
                    if inner1.starts_with('(') {
                        if let Some(cast_end) = find_matching(inner1, 0, '(', ')') {
                            let cast_ty = inner1[1..cast_end].trim();
                            if let Some(ty) = cast_ty.strip_suffix('*').map(|s| s.trim()) {
                                if scalar_size(ty).is_some() {
                                    let addr_part = inner1[cast_end + 1..].trim();
                                    if !addr_part.is_empty() {
                                        let (base, off) = split_base_and_offset(addr_part);
                                        if let Some((rep_base, total_off)) = matcher(base, off) {
                                            if !record_field(fields, total_off, ty, stride) {
                                                return None;
                                            }
                                            out.push_str(&format!("{rep_base}.f_{total_off}"));
                                            i = close1 + 1;
                                            continue;
                                        }
                                    }
                                }
                            }
                        }
                    }
                    // Form B: `*(T *)(ADDR)`
                    if let Some(ty) = inner1.strip_suffix('*').map(|s| s.trim()) {
                        if scalar_size(ty).is_some() {
                            let after_cast = close1 + 1;
                            let ws2 = input[after_cast..].len()
                                - input[after_cast..].trim_start().len();
                            let p2 = after_cast + ws2;
                            if p2 < bytes.len() && bytes[p2] == b'(' {
                                if let Some(close2) = find_matching(input, p2, '(', ')') {
                                    let addr_part = &input[p2 + 1..close2];
                                    let (base, off) = split_base_and_offset(addr_part);
                                    if let Some((rep_base, total_off)) = matcher(base, off) {
                                        if !record_field(fields, total_off, ty, stride) {
                                            return None;
                                        }
                                        out.push_str(&format!("{rep_base}.f_{total_off}"));
                                        i = close2 + 1;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        let ch = input[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    Some(out)
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut last = 0;
    for (i, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                out.push(&s[last..i]);
                last = i + 1;
            }
            _ => {}
        }
    }
    out.push(&s[last..]);
    out
}

/// Parse `if (BOUND > 0)` condition, returning `BOUND`.
fn parse_gt_zero_cond(cond: &str) -> Option<&str> {
    let c = strip_outer_parens(cond);
    let (lhs, rhs) = c.split_once('>')?;
    if rhs.starts_with('=') {
        return None;
    }
    if parse_int(strip_outer_parens(rhs)) == Some(0) {
        let b = strip_outer_parens(lhs);
        if !b.is_empty() {
            return Some(b);
        }
    }
    None
}

/// Parse `while (CTR < BOUND)` condition, returning `(CTR, BOUND)`.
fn parse_lt_cond(cond: &str) -> Option<(&str, &str)> {
    let c = strip_outer_parens(cond);
    let (lhs, rhs) = c.split_once('<')?;
    if rhs.starts_with('=') {
        return None;
    }
    let ctr = strip_outer_parens(lhs);
    let bound = strip_outer_parens(rhs);
    if is_valid_ident(ctr) && !bound.is_empty() {
        return Some((ctr, bound));
    }
    None
}

/// Find the innermost guarded `if (B > 0) { ... do { ... } while (ctr < B); ... }` loop in `text`
/// that has not yet been converted to `for`, and rewrite it in place.
/// Returns `Some((new_text, removed_vars))` if a loop was rewritten.
fn rewrite_one_guarded_loop(
    text: &str,
    global: &str,
    stride: usize,
    fields: &mut BTreeMap<usize, String>,
) -> Option<(String, Vec<String>)> {
    // Collect all candidate `if (...) { ... }` spans, then pick the innermost one containing a
    // direct `do { ... } while (ctr < B);` (no nested `do {` inside its `do` body).
    let mut candidates: Vec<(usize, usize, usize, usize, String)> = Vec::new();
    let mut pos = 0;
    while let Some(rel) = text[pos..].find("if") {
        let if_start = pos + rel;
        let before_ok = if_start == 0 || !is_ident(text[..if_start].chars().next_back().unwrap());
        let after_if = if_start + 2;
        let after_ok =
            after_if >= text.len() || !is_ident(text[after_if..].chars().next().unwrap());
        if before_ok && after_ok {
            let rest = &text[after_if..];
            let ws1 = rest.len() - rest.trim_start().len();
            if rest[ws1..].starts_with('(') {
                let open_p = after_if + ws1;
                if let Some(close_p) = find_matching(text, open_p, '(', ')') {
                    let cond = &text[open_p + 1..close_p];
                    if let Some(bound) = parse_gt_zero_cond(cond) {
                        let after_p = &text[close_p + 1..];
                        let ws2 = after_p.len() - after_p.trim_start().len();
                        if after_p[ws2..].starts_with('{') {
                            let open_b = close_p + 1 + ws2;
                            if let Some(close_b) = find_matching(text, open_b, '{', '}') {
                                candidates.push((
                                    if_start,
                                    open_b,
                                    close_b,
                                    close_b - if_start,
                                    bound.to_string(),
                                ));
                            }
                        }
                    }
                }
            }
        }
        pos = if_start + 2;
    }

    // Process smallest (innermost) first.
    candidates.sort_by_key(|c| c.3);

    for (if_start, open_b, close_b, _, bound) in candidates {
        let if_inner = &text[open_b + 1..close_b];
        // Find top-level `do` inside `if_inner`.
        let Some((do_kw, do_open, do_close, while_end, ctr, while_bound)) =
            find_top_level_do_while(if_inner)
        else {
            continue;
        };
        if while_bound != bound {
            continue;
        }
        // Skip if the `do` body itself still contains an unconverted `do` loop.
        let do_body = &if_inner[do_open + 1..do_close];
        if contains_ident(do_body, "do") {
            continue;
        }

        let pre_stmts_str = &if_inner[..do_kw];
        let post_stmts_str = &if_inner[while_end..];

        // Parse pre-statements inside the `if` before `do {`.
        let mut cursor_var: Option<String> = None;
        let mut offset_var: Option<String> = None;
        let mut has_ctr_init_inside = false;
        let mut kept_pre_lines: Vec<&str> = Vec::new();
        let mut bad_pre = false;

        for line in pre_stmts_str.lines() {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            if let Some((lhs, rhs)) = parse_simple_assign(t) {
                if lhs == ctr && parse_int(strip_outer_parens(rhs)) == Some(0) {
                    has_ctr_init_inside = true;
                    continue;
                }
                if is_valid_ident(lhs) && strip_outer_parens(rhs) == global {
                    if cursor_var.is_some() {
                        bad_pre = true;
                        break;
                    }
                    cursor_var = Some(lhs.to_string());
                    continue;
                }
                if is_valid_ident(lhs) && is_zero_init_rhs(rhs) {
                    if offset_var.is_some() {
                        bad_pre = true;
                        break;
                    }
                    offset_var = Some(lhs.to_string());
                    continue;
                }
            }
            kept_pre_lines.push(line);
        }
        if bad_pre || !kept_pre_lines.is_empty() {
            continue;
        }

        // Parse post-statements after `while (...);` inside the `if`.
        let mut bad_post = false;
        for line in post_stmts_str.lines() {
            let t = line.trim();
            if t.is_empty() {
                continue;
            }
            // Allow trailing `ctr = 0;` right before a subsequent loop on `ctr`.
            if let Some((lhs, rhs)) = parse_simple_assign(t) {
                if lhs == ctr && parse_int(strip_outer_parens(rhs)) == Some(0) {
                    continue;
                }
            }
            bad_post = true;
            break;
        }
        if bad_post {
            continue;
        }

        // Also check if `ctr = 0;` immediately precedes `if (bound > 0)`.
        let mut replace_start = if_start;
        if !has_ctr_init_inside {
            let before = text[..if_start].trim_end();
            if let Some(prev_nl) = before.rfind('\n') {
                let prev_line = before[prev_nl + 1..].trim();
                if let Some((lhs, rhs)) = parse_simple_assign(prev_line) {
                    if lhs == ctr && parse_int(strip_outer_parens(rhs)) == Some(0) {
                        replace_start = prev_nl + 1;
                    }
                }
            }
        }

        // Scan `do_body` lines for:
        // - `ctr++;` / `ctr += 1;` (must appear exactly once)
        // - `cursor += STRIDE;` (if cursor_var is set)
        // - `offset += STRIDE;` (if offset_var is set)
        // - `local_cursor = G + offset;` (binds a body-local cursor if offset_var is set)
        let mut body_cursor_var = cursor_var.clone();
        let mut ctr_inc_count = 0usize;
        let mut cursor_step_count = 0usize;
        let mut offset_step_count = 0usize;
        let mut filtered_lines: Vec<&str> = Vec::new();

        for line in do_body.lines() {
            let t = line.trim();
            if let Some(v) = parse_unit_inc(t) {
                if v == ctr {
                    ctr_inc_count += 1;
                    continue;
                }
            }
            if let Some((v, step)) = parse_add_assign_const(t) {
                if step == stride {
                    if body_cursor_var.as_deref() == Some(v) {
                        cursor_step_count += 1;
                        continue;
                    }
                    if offset_var.as_deref() == Some(v) {
                        offset_step_count += 1;
                        continue;
                    }
                }
            }
            if let Some((lhs, rhs)) = parse_simple_assign(t) {
                if is_valid_ident(lhs) {
                    if let Some(off_id) = parse_global_plus_ident(rhs, global) {
                        if offset_var.as_deref() == Some(off_id) {
                            if body_cursor_var.is_none()
                                || body_cursor_var.as_deref() == Some(lhs)
                            {
                                body_cursor_var = Some(lhs.to_string());
                                continue;
                            }
                        }
                    }
                }
            }
            filtered_lines.push(line);
        }

        if ctr_inc_count != 1 {
            continue;
        }
        // If we had a pre-init cursor, it must have been stepped by `stride`.
        if cursor_var.is_some() && cursor_step_count != 1 {
            continue;
        }
        // If we had a pre-init offset, it must have been stepped by `stride`.
        if offset_var.is_some() && offset_step_count != 1 {
            continue;
        }

        let mut new_body = filtered_lines.join("\n");
        let mut removed_vars = Vec::new();

        if let Some(ref cur) = body_cursor_var {
            let rep = format!("{global}[{ctr}]");
            let Some(rewritten) = rewrite_derefs(&new_body, stride, fields, |base, off| {
                if base == cur.as_str() {
                    Some((rep.clone(), off))
                } else {
                    None
                }
            }) else {
                continue;
            };
            new_body = rewritten;
            // Ensure no leftover references to cursor or offset remain in the loop body.
            if contains_ident(&new_body, cur) {
                continue;
            }
            removed_vars.push(cur.clone());
        }
        if let Some(ref off_v) = offset_var {
            if contains_ident(&new_body, off_v) {
                continue;
            }
            removed_vars.push(off_v.clone());
        }

        // Preserve leading indentation of the `if` line.
        let line_start = text[..replace_start]
            .rfind('\n')
            .map(|p| p + 1)
            .unwrap_or(0);
        let indent: String = text[line_start..if_start]
            .chars()
            .take_while(|c| *c == ' ' || *c == '\t')
            .collect();

        let for_stmt = format!(
            "{indent}for ({ctr} = 0; {ctr} < {bound}; {ctr}++)\n{indent}{{{new_body}\n{indent}}}"
        );

        let mut result = String::with_capacity(text.len());
        result.push_str(&text[..replace_start]);
        result.push_str(&for_stmt);
        result.push_str(&text[close_b + 1..]);
        return Some((result, removed_vars));
    }

    None
}

/// Find a top-level `do { ... } while (ctr < bound);` inside `block`.
/// Returns `(do_start, open_brace, close_brace, semi_end, ctr, bound)`.
fn find_top_level_do_while(block: &str) -> Option<(usize, usize, usize, usize, String, String)> {
    let mut depth = 0i32;
    let bytes = block.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' => {
                depth -= 1;
                i += 1;
            }
            b'd' if depth == 0 && block[i..].starts_with("do") => {
                let before_ok = i == 0 || !is_ident(block[..i].chars().next_back().unwrap());
                let after = i + 2;
                let after_ok =
                    after >= block.len() || !is_ident(block[after..].chars().next().unwrap());
                if before_ok && after_ok {
                    let rest = &block[after..];
                    let ws = rest.len() - rest.trim_start().len();
                    if rest[ws..].starts_with('{') {
                        let open_b = after + ws;
                        if let Some(close_b) = find_matching(block, open_b, '{', '}') {
                            let after_b = &block[close_b + 1..];
                            let ws2 = after_b.len() - after_b.trim_start().len();
                            if after_b[ws2..].starts_with("while") {
                                let w_after = close_b + 1 + ws2 + 5;
                                let rest_w = &block[w_after..];
                                let ws3 = rest_w.len() - rest_w.trim_start().len();
                                if rest_w[ws3..].starts_with('(') {
                                    let open_p = w_after + ws3;
                                    if let Some(close_p) = find_matching(block, open_p, '(', ')') {
                                        let after_p = &block[close_p + 1..];
                                        let ws4 = after_p.len() - after_p.trim_start().len();
                                        if after_p[ws4..].starts_with(';') {
                                            let semi_end = close_p + 1 + ws4 + 1;
                                            let cond = &block[open_p + 1..close_p];
                                            if let Some((ctr, bound)) = parse_lt_cond(cond) {
                                                return Some((
                                                    i,
                                                    open_b,
                                                    close_b,
                                                    semi_end,
                                                    ctr.to_string(),
                                                    bound.to_string(),
                                                ));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
    None
}

/// Remove dead local declarations `T var;` from the top of the function body when `var` is no
/// longer referenced anywhere in the body.
fn prune_unused_locals(body: &str, candidates: &BTreeSet<String>) -> String {
    let mut lines: Vec<&str> = body.lines().collect();
    let mut drop_idx: BTreeSet<usize> = BTreeSet::new();

    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        let Some(no_semi) = t.strip_suffix(';') else {
            continue;
        };
        if no_semi.contains('=') || no_semi.contains('(') || no_semi.contains('{') {
            continue;
        }
        // Last token is variable name (possibly preceded by `*`).
        let var = no_semi
            .split_whitespace()
            .last()
            .map(|s| s.trim_start_matches('*'))
            .unwrap_or("");
        if candidates.contains(var) {
            // Check if `var` appears on any OTHER line in `body`.
            let used_elsewhere = lines
                .iter()
                .enumerate()
                .any(|(j, other)| j != idx && contains_ident(other, var));
            if !used_elsewhere {
                drop_idx.insert(idx);
            }
        }
    }

    if drop_idx.is_empty() {
        return body.to_string();
    }
    lines = lines
        .into_iter()
        .enumerate()
        .filter(|(i, _)| !drop_idx.contains(i))
        .map(|(_, l)| l)
        .collect();
    lines.join("\n")
}

/// Build the `typedef struct { ... } __repair_entry_<global>_t;` definition of exact size `stride`.
fn build_struct_typedef(global: &str, stride: usize, fields: &BTreeMap<usize, String>) -> Option<String> {
    let mut out = String::new();
    out.push_str("typedef struct {\n");
    let mut cur = 0usize;
    for (&off, ty) in fields {
        let sz = scalar_size(ty)?;
        if off < cur || off + sz > stride {
            return None;
        }
        if off > cur {
            let pad = off - cur;
            out.push_str(&format!("    u8 pad_{cur:X}[0x{pad:X}];\n"));
        }
        out.push_str(&format!("    {ty} f_{off};\n"));
        cur = off + sz;
    }
    if cur < stride {
        let pad = stride - cur;
        out.push_str(&format!("    u8 pad_{cur:X}[0x{pad:X}];\n"));
    }
    out.push_str(&format!("}} __repair_entry_{global}_t;"));
    Some(out)
}

/// Verify no remaining raw byte arithmetic on `global` (e.g. `G + ` or `= G;`) exists in `body`.
fn has_remaining_raw_global_use(body: &str, global: &str) -> bool {
    let mut pos = 0;
    while let Some(rel) = body[pos..].find(global) {
        let abs = pos + rel;
        let before_ok = abs == 0 || !is_ident(body[..abs].chars().next_back().unwrap());
        let after = abs + global.len();
        let after_ok = after >= body.len() || !is_ident(body[after..].chars().next().unwrap());
        if before_ok && after_ok {
            let rest = body[after..].trim_start();
            if !rest.starts_with('[') {
                return true;
            }
        }
        pos = abs + 1;
    }
    false
}

fn rewrite_source(src: &str, func_name: &str) -> Vec<String> {
    let externs = find_extern_byte_ptrs(src);
    if externs.is_empty() {
        return Vec::new();
    }
    let Some((fn_open, fn_close)) = find_function_body(src, func_name) else {
        return Vec::new();
    };
    let orig_body = &src[fn_open + 1..fn_close];
    let mut results = Vec::new();

    for (decl_start, decl_end, global) in externs {
        if !contains_ident(orig_body, &global) {
            continue;
        }
        let Some(stride) = infer_stride_for_global(orig_body, &global) else {
            continue;
        };

        let mut fields: BTreeMap<usize, String> = BTreeMap::new();
        let mut body = orig_body.to_string();
        let mut removed_vars: BTreeSet<String> = BTreeSet::new();
        let mut loops_rewritten = 0usize;

        while let Some((next_body, vars)) =
            rewrite_one_guarded_loop(&body, &global, stride, &mut fields)
        {
            body = next_body;
            for v in vars {
                removed_vars.insert(v);
            }
            loops_rewritten += 1;
            if loops_rewritten > 16 {
                break;
            }
        }

        if loops_rewritten == 0 {
            continue;
        }

        // Rewrite direct `*((T *)((G + (IDX * STRIDE)) + OFF))` accesses.
        let Some(body_after_direct) = rewrite_derefs(&body, stride, &mut fields, |base, off| {
            let idx = parse_global_plus_scaled(base, &global, stride)?;
            Some((format!("{global}[{idx}]"), off))
        }) else {
            continue;
        };
        body = body_after_direct;

        if fields.is_empty() || has_remaining_raw_global_use(&body, &global) {
            continue;
        }

        body = prune_unused_locals(&body, &removed_vars);

        let Some(typedef_str) = build_struct_typedef(&global, stride, &fields) else {
            continue;
        };
        let new_decl = format!("{typedef_str}\nextern __repair_entry_{global}_t *{global};");

        let mut out = String::with_capacity(src.len() + new_decl.len());
        if decl_end <= fn_open {
            out.push_str(&src[..decl_start]);
            out.push_str(&new_decl);
            out.push_str(&src[decl_end..fn_open + 1]);
            out.push_str(&body);
            out.push_str(&src[fn_close..]);
        } else {
            continue;
        }

        if out != src && !results.contains(&out) {
            results.push(out);
        }
    }

    results
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let func_name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = Vec::new();
    let mut push = |s: String| {
        let t = cs(&s);
        if t != source && !out.iter().any(|(_, o)| *o == t) {
            out.push((cs(FAMILY), t));
        }
    };
    for s in rewrite_source(&src, &func_name) {
        push(s);
    }
    if let Some(open) = unfence(source, name) {
        let open_s: String = open.iter().collect();
        for s in rewrite_source(&open_s, &func_name) {
            push(s);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_ptr_strided_struct_for_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PENDING_SORT_BEST: &str = r#"extern f32 sPendingSortSentinel;
extern s32 gPendingEntryCountA;
extern u8 *gPendingSortOrder;
extern u8 *gPendingEntryListA;
void func_80206BE4(void)
{
  s32 i;
  s32 j;
  s32 k;
  f32 max;
  u8 *e;
  u8 *e_c;
  i = 0;
  if (gPendingEntryCountA > 0)
  {
    do
    {
      max = -1000000.0f;
      j = 0;
      if (gPendingEntryCountA > 0)
      {
        k = gPendingSortOrder[i] * 0;
        e = gPendingEntryListA;
        do
        {
          if (max < (*((f32 *) (e + 4))))
          {
            gPendingSortOrder[i] = j;
            e = gPendingEntryListA + k;
            max = *((f32 *) (e + 4));
          }
          j++;
          k += 0x24;
          e += 0x24;
        }
        while (j < gPendingEntryCountA);
      }
      *((f32 *) ((gPendingEntryListA + (gPendingSortOrder[i] * 0x24)) + 4)) = -(*((f32 *) ((gPendingEntryListA + (gPendingSortOrder[i] * 0x24)) + 4)));
      i++;
    }
    while (i < gPendingEntryCountA);
    i = 0;
  }
  if (gPendingEntryCountA > 0)
  {
    j = 0;
    do
    {
      i++;
      e_c = gPendingEntryListA + j;
      if ((*((f32 *) (e_c + 4))) < 0.0f)
      {
        *((f32 *) (e_c + 4)) = -(*((f32 *) (e_c + 4)));
      }
      j += 0x24;
    }
    while (i < gPendingEntryCountA);
  }
}
"#;

    #[test]
    fn rewrites_global_ptr_strided_loops_to_struct_for_loops() {
        let v = variants(&cs(PENDING_SORT_BEST), &cs("func_80206BE4"));
        assert_eq!(v.len(), 1, "expected 1 variant, got {}", v.len());
        assert_eq!(v[0].0, cs(FAMILY));
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("typedef struct {"), "{out}");
        assert!(out.contains("f32 f_4;"), "{out}");
        assert!(out.contains("u8 pad_8[0x1C];"), "{out}");
        assert!(out.contains("extern __repair_entry_gPendingEntryListA_t *gPendingEntryListA;"), "{out}");
        assert!(out.contains("for (i = 0; i < gPendingEntryCountA; i++)"), "{out}");
        assert!(out.contains("for (j = 0; j < gPendingEntryCountA; j++)"), "{out}");
        assert!(out.contains("gPendingEntryListA[j].f_4"), "{out}");
        assert!(out.contains("gPendingEntryListA[gPendingSortOrder[i]].f_4"), "{out}");
        assert!(out.contains("gPendingEntryListA[i].f_4"), "{out}");
        assert!(!out.contains("u8 *e;"), "{out}");
        assert!(!out.contains("u8 *e_c;"), "{out}");
        assert!(!out.contains("s32 k;"), "{out}");
        assert!(!out.contains("while ("), "{out}");
    }

    #[test]
    fn skips_when_stride_is_ambiguous() {
        let src = r#"extern s32 gCount;
extern u8 *gList;
void f(void) {
  s32 i;
  u8 *p;
  if (gCount > 0) {
    i = 0;
    p = gList;
    do {
      *((f32 *)(p + 4)) = 0.0f;
      i++;
      p += 0x24;
    } while (i < gCount);
  }
  if (gCount > 0) {
    i = 0;
    p = gList;
    do {
      *((f32 *)(p + 4)) = 1.0f;
      i++;
      p += 0x18;
    } while (i < gCount);
  }
}
"#;
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
