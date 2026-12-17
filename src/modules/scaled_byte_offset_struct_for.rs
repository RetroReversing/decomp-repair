//! Rust-only repair: strength-reduced byte-offset `do`/`while` loop over a global record pool
//! (`i = 0; if (N > 0) { do { p = (u8 *)(i + pool); ... i += STRIDE; } while (i < N * STRIDE); }`,
//! including shift-add expansions of `N * STRIDE` and empty `if (...) {} else if (...) {} else`
//! skip arms), rewritten as a typed `STRIDE`-byte struct pointer and natural `for (i = 0; i < N; i++)`
//! loop with `continue;` guards.
//!
//! Under IDO (`-O2 -mips2`), a loop `for (i = 0; i < gCount; i++)` indexing a heap-allocated pool
//! of `STRIDE`-byte structs (`p = &gPool[i];`) with `if (...) continue;` early skips is strength-
//! reduced by IDO into a byte-offset loop (`i += STRIDE; while (i < shift_add(gCount, STRIDE))`).
//! When decompiled or tuned in the byte-offset form, IDO allocates temporary registers differently
//! (e.g. stalling at score 140 on `func_8023403C` with 28 register differences). Restoring the
//! typed struct pointer, `for (i = 0; i < N; i++)` loop, and `continue;` guards lets IDO emit
//! its own strength reduction and reproduces the target byte-identically (140 -> 0).

use super::scaffold_strip::unfence;
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scaled_byte_offset_struct_for",
    families: &["scaled_byte_offset_struct_for"],
    needs: &["source", "name"],
    order: 170,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scaled_byte_offset_struct_for";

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

fn strip_leading_cast(mut s: &str) -> &str {
    loop {
        let t = strip_outer_parens(s);
        if !t.starts_with('(') {
            return t;
        }
        let Some(close) = find_matching(t, 0, '(', ')') else {
            return t;
        };
        let cast_inner = t[1..close].trim();
        let rest = t[close + 1..].trim();
        if !rest.is_empty() && is_c_type_like(cast_inner) {
            s = rest;
        } else {
            return t;
        }
    }
}

fn is_c_type_like(s: &str) -> bool {
    let t = s.trim().trim_end_matches('*').trim();
    matches!(
        t,
        "u8" | "s8"
            | "u16"
            | "s16"
            | "u32"
            | "s32"
            | "char"
            | "short"
            | "int"
            | "unsigned"
            | "unsigned int"
            | "unsigned short"
            | "unsigned char"
            | "signed char"
            | "void"
    )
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

fn count_ident_occurrences(hay: &str, ident: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while let Some(pos) = hay[start..].find(ident) {
        let abs = start + pos;
        let before_ok = abs == 0 || !is_ident(hay[..abs].chars().next_back().unwrap());
        let after = abs + ident.len();
        let after_ok = after >= hay.len() || !is_ident(hay[after..].chars().next().unwrap());
        if before_ok && after_ok {
            count += 1;
        }
        start = abs + 1;
    }
    count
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

/// Evaluate a pure integer expression in one variable `var_name` at `var_val`.
/// Supports `+`, `-`, `*`, `<<`, `>>`, parentheses, integer literals, and integer casts.
fn eval_expr_at(expr: &str, var_name: &str, var_val: i64) -> Option<i64> {
    let s = strip_leading_cast(expr);
    if s == var_name {
        return Some(var_val);
    }
    if let Some(n) = parse_int(s) {
        return Some(n as i64);
    }
    // Lowest precedence: << and >> (left-to-right, so scan right-to-left)
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for i in (1..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => depth -= 1,
            b'<' if depth == 0 && bytes[i - 1] == b'<' => {
                let l = eval_expr_at(&s[..i - 1], var_name, var_val)?;
                let r = eval_expr_at(&s[i + 1..], var_name, var_val)?;
                if !(0..63).contains(&r) {
                    return None;
                }
                return l.checked_shl(r as u32);
            }
            b'>' if depth == 0 && bytes[i - 1] == b'>' => {
                let l = eval_expr_at(&s[..i - 1], var_name, var_val)?;
                let r = eval_expr_at(&s[i + 1..], var_name, var_val)?;
                if !(0..63).contains(&r) {
                    return None;
                }
                return l.checked_shr(r as u32);
            }
            _ => {}
        }
    }
    // Next precedence: + and - (binary)
    depth = 0;
    for i in (1..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => depth -= 1,
            b'+' | b'-' if depth == 0 => {
                let lhs = s[..i].trim();
                let rhs = s[i + 1..].trim();
                if lhs.is_empty() || rhs.is_empty() {
                    continue;
                }
                let l = eval_expr_at(lhs, var_name, var_val)?;
                let r = eval_expr_at(rhs, var_name, var_val)?;
                return if bytes[i] == b'+' {
                    l.checked_add(r)
                } else {
                    l.checked_sub(r)
                };
            }
            _ => {}
        }
    }
    // Highest precedence: *
    depth = 0;
    for i in (1..bytes.len()).rev() {
        match bytes[i] {
            b')' | b']' => depth += 1,
            b'(' | b'[' => depth -= 1,
            b'*' if depth == 0 => {
                let l = eval_expr_at(&s[..i], var_name, var_val)?;
                let r = eval_expr_at(&s[i + 1..], var_name, var_val)?;
                return l.checked_mul(r);
            }
            _ => {}
        }
    }
    None
}

/// Check whether `expr` is linearly equal to `var_name * stride`.
fn expr_equals_scaled(expr: &str, var_name: &str, stride: usize) -> bool {
    let s = stride as i64;
    eval_expr_at(expr, var_name, 0) == Some(0)
        && eval_expr_at(expr, var_name, 1) == Some(s)
        && eval_expr_at(expr, var_name, 7) == Some(7 * s)
}

/// Find `extern <ty> <NAME>;` where `<ty>` is `s32`, `u32`, `u8 *`, `s8 *`, `char *`, or `void *`.
/// Returns `(byte_start, byte_end, name)`.
fn find_extern_pool_decls(src: &str) -> Vec<(usize, usize, String)> {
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
            // Pointer form: `u8 *NAME`, `s8 *NAME`, `char *NAME`, `void *NAME`
            let mut matched = false;
            for base in ["u8", "s8", "char", "void"] {
                if let Some(rest) = inner.strip_prefix(base) {
                    if rest.starts_with(|c: char| c.is_whitespace() || c == '*') {
                        if let Some(name) = rest.trim().strip_prefix('*') {
                            let name = name.trim();
                            if is_valid_ident(name) {
                                out.push((start, end, name.to_string()));
                                matched = true;
                                break;
                            }
                        }
                    }
                }
            }
            if !matched {
                // Integer form: `s32 NAME`, `u32 NAME`
                for base in ["s32", "u32"] {
                    if let Some(rest) = inner.strip_prefix(base) {
                        if rest.starts_with(|c: char| c.is_whitespace()) {
                            let name = rest.trim();
                            if is_valid_ident(name) {
                                out.push((start, end, name.to_string()));
                                break;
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

fn find_function_body(src: &str, func_name: &str) -> Option<(usize, usize)> {
    let mut start = 0;
    while let Some(rel) = src[start..].find(func_name) {
        let abs = start + rel;
        let before_ok = abs == 0 || !is_ident(src[..abs].chars().next_back().unwrap());
        let after = abs + func_name.len();
        let after_ok = after >= src.len() || !is_ident(src[after..].chars().next().unwrap());
        if before_ok && after_ok {
            let rest = &src[after..];
            let ws1 = rest.len() - rest.trim_start().len();
            if rest[ws1..].starts_with('(') {
                let open_p = after + ws1;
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
                if !matches!(
                    prev,
                    b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^'
                ) && next != b'='
                {
                    return Some((s[..i].trim(), s[i + 1..].trim()));
                }
            }
            _ => {}
        }
    }
    None
}

fn parse_add_assign_const(stmt: &str) -> Option<(&str, usize)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some((lhs, rhs)) = s.split_once("+=") {
        let lhs = lhs.trim();
        if is_valid_ident(lhs) {
            if let Some(k) = parse_int(rhs) {
                return Some((lhs, k));
            }
        }
    }
    if let Some((lhs, rhs)) = parse_simple_assign(stmt) {
        if is_valid_ident(lhs) {
            if let Some((a, b)) = strip_outer_parens(rhs).split_once('+') {
                if strip_outer_parens(a) == lhs {
                    if let Some(k) = parse_int(b) {
                        return Some((lhs, k));
                    }
                }
            }
        }
    }
    None
}

/// Parse `if (COUNT > 0)` or `if ((s32) COUNT > 0)` or `if (COUNT != 0)` returning `COUNT`.
fn parse_count_guard(cond: &str) -> Option<&str> {
    let c = strip_outer_parens(cond);
    for op in [">", "!="] {
        if let Some((lhs, rhs)) = c.split_once(op) {
            if op == ">" && rhs.starts_with('=') {
                continue;
            }
            if parse_int(strip_outer_parens(rhs)) == Some(0) {
                let count = strip_leading_cast(lhs);
                if is_valid_ident(count) {
                    return Some(count);
                }
            }
        }
    }
    None
}

/// Find top-level `do { ... } while (VAR < BOUND);` in `text`.
/// Returns `(do_kw, do_open, do_close, while_end, var, bound_expr)`.
fn find_top_level_do_while(text: &str) -> Option<(usize, usize, usize, usize, String, String)> {
    let mut depth = 0i32;
    let bytes = text.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'{' => depth += 1,
            b'}' => depth -= 1,
            b'd' if depth == 0 && text[i..].starts_with("do") => {
                let before_ok = i == 0 || !is_ident(text[..i].chars().next_back().unwrap());
                let after = i + 2;
                let after_ok =
                    after >= text.len() || !is_ident(text[after..].chars().next().unwrap());
                if before_ok && after_ok {
                    let rest = &text[after..];
                    let ws1 = rest.len() - rest.trim_start().len();
                    if rest[ws1..].starts_with('{') {
                        let do_open = after + ws1;
                        let do_close = find_matching(text, do_open, '{', '}')?;
                        let after_close = &text[do_close + 1..];
                        let ws2 = after_close.len() - after_close.trim_start().len();
                        let after_ws2 = &after_close[ws2..];
                        if let Some(after_while) = after_ws2.strip_prefix("while") {
                            let ws3 = after_while.len() - after_while.trim_start().len();
                            if after_while[ws3..].starts_with('(') {
                                let p_open = do_close + 1 + ws2 + 5 + ws3;
                                let p_close = find_matching(text, p_open, '(', ')')?;
                                let after_p = &text[p_close + 1..];
                                let ws4 = after_p.len() - after_p.trim_start().len();
                                if after_p[ws4..].starts_with(';') {
                                    let while_end = p_close + 1 + ws4 + 1;
                                    let cond = strip_outer_parens(&text[p_open + 1..p_close]);
                                    if let Some((lhs, rhs)) = cond.split_once('<') {
                                        if !rhs.starts_with('=') {
                                            let var = strip_outer_parens(lhs);
                                            let bound = strip_outer_parens(rhs);
                                            if is_valid_ident(var) && !bound.is_empty() {
                                                return Some((
                                                    i,
                                                    do_open,
                                                    do_close,
                                                    while_end,
                                                    var.to_string(),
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
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// Check if `rhs` is `(cast?)(offset_var + pool)` or `(cast?)(pool + offset_var)`.
fn matches_pool_plus_offset(rhs: &str, pool: &str, offset_var: &str) -> bool {
    let r = strip_leading_cast(rhs);
    if let Some((a, b)) = r.split_once('+') {
        let a = strip_leading_cast(a);
        let b = strip_leading_cast(b);
        (a == offset_var && b == pool) || (a == pool && b == offset_var)
    } else {
        false
    }
}

/// Find local pointer declaration `u8 *p;` / `s8 *p;` / `char *p;` / `void *p;` in function body.
/// Returns `(byte_start, byte_end, elem_type_for_subscript)`.
fn find_local_ptr_decl(func_body: &str, ptr_var: &str) -> Option<(usize, usize, String)> {
    let mut offset = 0;
    for line in func_body.split_inclusive('\n') {
        let t = line.trim();
        if let Some(no_semi) = t.strip_suffix(';') {
            for base in ["u8", "s8", "char", "void"] {
                if let Some(rest) = no_semi.strip_prefix(base) {
                    if rest.starts_with(|c: char| c.is_whitespace() || c == '*') {
                        if let Some(name) = rest.trim().strip_prefix('*') {
                            if name.trim() == ptr_var {
                                let start_in_line = line.find(t).unwrap_or(0);
                                let abs_start = offset + start_in_line;
                                let abs_end = abs_start + t.len();
                                return Some((abs_start, abs_end, base.to_string()));
                            }
                        }
                    }
                }
            }
        }
        offset += line.len();
    }
    None
}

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

/// Rewrite all byte/typed dereferences through `ptr_var` (`p[K]`, `*(T *)(p + K)`, `*((T *)(p + K))`,
/// `*(T *)p`, `M2C_FIELD(p, T *, K)`) into `p->f_<K>`, recording fields in `fields`.
fn rewrite_ptr_accesses(
    input: &str,
    ptr_var: &str,
    ptr_elem_ty: &str,
    stride: usize,
    fields: &mut BTreeMap<usize, String>,
) -> Option<String> {
    let mut out = String::with_capacity(input.len());
    let mut i = 0;
    let bytes = input.as_bytes();

    while i < bytes.len() {
        // 1. M2C_FIELD(p, T *, off)
        if input[i..].starts_with("M2C_FIELD(") {
            let open = i + "M2C_FIELD".len();
            if let Some(close) = find_matching(input, open, '(', ')') {
                let parts = split_top_level_commas(&input[open + 1..close]);
                if parts.len() == 3 {
                    let base = strip_outer_parens(parts[0].trim());
                    let ty_ptr = parts[1].trim();
                    let off_s = parts[2].trim();
                    if base == ptr_var {
                        if let (Some(ty), Some(off)) = (
                            ty_ptr.strip_suffix('*').map(|s| s.trim()),
                            parse_int(off_s),
                        ) {
                            if record_field(fields, off, ty, stride) {
                                out.push_str(&format!("{ptr_var}->f_{off}"));
                                i = close + 1;
                                continue;
                            } else {
                                return None;
                            }
                        }
                    }
                }
            }
        }

        // 2. `*(T *)(p + off)` or `*((T *)(p + off))` or `*(T *)p`
        if bytes[i] == b'*' {
            let after_star = i + 1;
            let ws = input[after_star..].len() - input[after_star..].trim_start().len();
            let p1 = after_star + ws;
            if p1 < bytes.len() && bytes[p1] == b'(' {
                if let Some(close1) = find_matching(input, p1, '(', ')') {
                    let inner1 = input[p1 + 1..close1].trim();
                    // Form A: `*((T *)(addr))`
                    if inner1.starts_with('(') {
                        if let Some(cast_end) = find_matching(inner1, 0, '(', ')') {
                            let cast_ty = inner1[1..cast_end].trim();
                            if let Some(ty) = cast_ty.strip_suffix('*').map(|s| s.trim()) {
                                if scalar_size(ty).is_some() {
                                    let addr_part = inner1[cast_end + 1..].trim();
                                    let (base, off) = split_base_and_offset(addr_part);
                                    if strip_leading_cast(base) == ptr_var {
                                        if !record_field(fields, off, ty, stride) {
                                            return None;
                                        }
                                        out.push_str(&format!("{ptr_var}->f_{off}"));
                                        i = close1 + 1;
                                        continue;
                                    }
                                }
                            }
                        }
                    }
                    // Form B: `*(T *)(addr)` or `*(T *)p`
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
                                    if strip_leading_cast(base) == ptr_var {
                                        if !record_field(fields, off, ty, stride) {
                                            return None;
                                        }
                                        out.push_str(&format!("{ptr_var}->f_{off}"));
                                        i = close2 + 1;
                                        continue;
                                    }
                                }
                            } else if input[p2..].starts_with(ptr_var) {
                                let end_id = p2 + ptr_var.len();
                                let after_ok = end_id >= input.len()
                                    || !is_ident(input[end_id..].chars().next().unwrap());
                                if after_ok {
                                    if !record_field(fields, 0, ty, stride) {
                                        return None;
                                    }
                                    out.push_str(&format!("{ptr_var}->f_0"));
                                    i = end_id;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }

        // 3. `p[K]` when `ptr_elem_ty` is `u8`, `s8`, or `char`
        if scalar_size(ptr_elem_ty) == Some(1) && input[i..].starts_with(ptr_var) {
            let before_ok = i == 0 || !is_ident(input[..i].chars().next_back().unwrap());
            let after_id = i + ptr_var.len();
            if before_ok && after_id < bytes.len() && bytes[after_id] == b'[' {
                if let Some(close_br) = find_matching(input, after_id, '[', ']') {
                    let idx_s = input[after_id + 1..close_br].trim();
                    if let Some(off) = parse_int(idx_s) {
                        if !record_field(fields, off, ptr_elem_ty, stride) {
                            return None;
                        }
                        out.push_str(&format!("{ptr_var}->f_{off}"));
                        i = close_br + 1;
                        continue;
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

/// Flatten a top-level `if (C1) { } else if (C2) { } ... else { REST }` chain where all leading
/// arms are empty into `if (C1) { continue; } if (C2) { continue; } REST`.
fn flatten_empty_skip_chain(body: &str, indent: &str) -> Option<String> {
    let trimmed = body.trim();
    if !trimmed.starts_with("if") {
        return None;
    }
    let after_if = &trimmed[2..];
    if after_if.starts_with(is_ident) {
        return None;
    }
    let mut cur = trimmed;
    let mut skip_conds: Vec<String> = Vec::new();

    loop {
        let cur_t = cur.trim_start();
        let after_kw = cur_t.strip_prefix("if")?;
        if after_kw.starts_with(is_ident) {
            return None;
        }
        let ws1 = after_kw.len() - after_kw.trim_start().len();
        if !after_kw[ws1..].starts_with('(') {
            return None;
        }
        let open_p = ws1;
        let close_p = find_matching(after_kw, open_p, '(', ')')?;
        let cond = after_kw[open_p + 1..close_p].trim().to_string();
        let after_p = &after_kw[close_p + 1..];
        let ws2 = after_p.len() - after_p.trim_start().len();
        if !after_p[ws2..].starts_with('{') {
            return None;
        }
        let open_b = ws2;
        let close_b = find_matching(after_p, open_b, '{', '}')?;
        let arm_body = after_p[open_b + 1..close_b].trim();
        if !arm_body.is_empty() {
            return None;
        }
        skip_conds.push(cond);

        let after_b = after_p[close_b + 1..].trim_start();
        let Some(after_else) = after_b.strip_prefix("else") else {
            return None;
        };
        if after_else.starts_with(is_ident) {
            return None;
        }
        let after_else_t = after_else.trim_start();
        if after_else_t.starts_with("if") && !after_else_t[2..].starts_with(is_ident) {
            cur = after_else_t;
            continue;
        }
        if !after_else_t.starts_with('{') {
            return None;
        }
        let final_close = find_matching(after_else_t, 0, '{', '}')?;
        if !after_else_t[final_close + 1..].trim().is_empty() {
            return None;
        }
        let final_body = after_else_t[1..final_close].trim();
        let mut out = String::new();
        for c in &skip_conds {
            out.push_str(&format!("{indent}if ({c}) {{\n{indent}  continue;\n{indent}}}\n"));
        }
        for line in final_body.lines() {
            let lt = line.trim();
            if !lt.is_empty() {
                out.push_str(&format!("{indent}{lt}\n"));
            }
        }
        return Some(out);
    }
}

/// Build `typedef struct { ... } TypeName;` of exact byte size `stride`.
fn build_struct_typedef(
    type_name: &str,
    stride: usize,
    fields: &BTreeMap<usize, String>,
) -> Option<String> {
    let mut out = String::from("typedef struct {\n");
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
    out.push_str(&format!("}} {type_name};\n"));
    Some(out)
}

fn rewrite_once(src: &str, func_name: &str) -> Vec<String> {
    let Some((fn_open, fn_close)) = find_function_body(src, func_name) else {
        return Vec::new();
    };
    let fn_body = &src[fn_open + 1..fn_close];
    let pools = find_extern_pool_decls(src);
    if pools.is_empty() {
        return Vec::new();
    }

    let mut out_variants = Vec::new();

    for (ext_start, ext_end, pool_name) in pools {
        if count_ident_occurrences(fn_body, &pool_name) == 0 {
            continue;
        }

        // Scan `if (COUNT > 0) { ... do { ... } while (i < BOUND); }` blocks inside `fn_body`.
        let mut pos = 0;
        while let Some(rel) = fn_body[pos..].find("if") {
            let if_start = pos + rel;
            let before_ok =
                if_start == 0 || !is_ident(fn_body[..if_start].chars().next_back().unwrap());
            let after_if = if_start + 2;
            let after_ok =
                after_if >= fn_body.len() || !is_ident(fn_body[after_if..].chars().next().unwrap());
            pos = after_if;
            if !(before_ok && after_ok) {
                continue;
            }
            let rest = &fn_body[after_if..];
            let ws1 = rest.len() - rest.trim_start().len();
            if !rest[ws1..].starts_with('(') {
                continue;
            }
            let open_p = after_if + ws1;
            let Some(close_p) = find_matching(fn_body, open_p, '(', ')') else {
                continue;
            };
            let Some(count_ident) = parse_count_guard(&fn_body[open_p + 1..close_p]) else {
                continue;
            };
            let after_p = &fn_body[close_p + 1..];
            let ws2 = after_p.len() - after_p.trim_start().len();
            if !after_p[ws2..].starts_with('{') {
                continue;
            }
            let open_b = close_p + 1 + ws2;
            let Some(close_b) = find_matching(fn_body, open_b, '{', '}') else {
                continue;
            };

            let if_inner = &fn_body[open_b + 1..close_b];
            let Some((do_kw, do_open, do_close, while_end, offset_var, bound_expr)) =
                find_top_level_do_while(if_inner)
            else {
                continue;
            };

            // Check nothing extraneous sits after `while (...);` inside the `if`.
            if !if_inner[while_end..].trim().is_empty() {
                continue;
            }

            // Check `offset_var = 0;` either inside `if` before `do`, or on the line before `if`.
            let pre_if_inner = if_inner[..do_kw].trim();
            let mut replace_start = if_start;
            let mut init_found = false;
            if !pre_if_inner.is_empty() {
                if let Some((lhs, rhs)) = parse_simple_assign(pre_if_inner) {
                    if lhs == offset_var && parse_int(strip_outer_parens(rhs)) == Some(0) {
                        init_found = true;
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            } else {
                let before = fn_body[..if_start].trim_end();
                if let Some(prev_nl) = before.rfind('\n') {
                    let prev_line = before[prev_nl + 1..].trim();
                    if let Some((lhs, rhs)) = parse_simple_assign(prev_line) {
                        if lhs == offset_var && parse_int(strip_outer_parens(rhs)) == Some(0) {
                            replace_start = prev_nl + 1;
                            init_found = true;
                        }
                    }
                }
            }
            if !init_found {
                continue;
            }

            // Scan `do_body` for:
            // 1. First non-empty line: `p = (u8 *)(i + pool);`
            // 2. Last non-empty line: `i += STRIDE;`
            let do_body = &if_inner[do_open + 1..do_close];
            let lines: Vec<&str> = do_body.lines().collect();
            let first_non_empty = lines.iter().position(|l| !l.trim().is_empty());
            let last_non_empty = lines.iter().rposition(|l| !l.trim().is_empty());
            let (Some(first_idx), Some(last_idx)) = (first_non_empty, last_non_empty) else {
                continue;
            };
            if first_idx >= last_idx {
                continue;
            }
            let Some((ptr_var, ptr_rhs)) = parse_simple_assign(lines[first_idx].trim()) else {
                continue;
            };
            if !is_valid_ident(ptr_var) || !matches_pool_plus_offset(ptr_rhs, &pool_name, &offset_var) {
                continue;
            }
            let Some((step_var, stride)) = parse_add_assign_const(lines[last_idx].trim()) else {
                continue;
            };
            if step_var != offset_var || stride < 8 {
                continue;
            }

            // Verify `bound_expr` linearly equals `count_ident * stride`.
            if !expr_equals_scaled(&bound_expr, count_ident, stride) {
                continue;
            }

            // Verify `offset_var` is not used in the middle of the loop body or after the loop.
            let middle_body = lines[first_idx + 1..last_idx].join("\n");
            if count_ident_occurrences(&middle_body, &offset_var) > 0 {
                continue;
            }
            if count_ident_occurrences(&fn_body[close_b + 1..], &offset_var) > 0 {
                continue;
            }
            // Verify `pool_name` is not used elsewhere in `fn_body`.
            if count_ident_occurrences(fn_body, &pool_name) != 1 {
                continue;
            }

            // Find local pointer declaration `u8 *p;`.
            let Some((decl_s, decl_e, ptr_elem_ty)) = find_local_ptr_decl(fn_body, ptr_var) else {
                continue;
            };

            // Rewrite all dereferences through `ptr_var` in `middle_body`.
            let mut fields: BTreeMap<usize, String> = BTreeMap::new();
            let Some(rewritten_middle) =
                rewrite_ptr_accesses(&middle_body, ptr_var, &ptr_elem_ty, stride, &mut fields)
            else {
                continue;
            };
            if fields.is_empty() {
                continue;
            }

            let type_name = format!("__repair_rec_{pool_name}_t");
            let Some(struct_def) = build_struct_typedef(&type_name, stride, &fields) else {
                continue;
            };

            // Determine indentation of `if` statement.
            let line_start = fn_body[..if_start].rfind('\n').map(|n| n + 1).unwrap_or(0);
            let indent: String = fn_body[line_start..if_start]
                .chars()
                .take_while(|c| c.is_whitespace())
                .collect();
            let inner_indent = format!("{indent}  ");

            let final_middle = flatten_empty_skip_chain(&rewritten_middle, &inner_indent)
                .unwrap_or_else(|| format!("{rewritten_middle}\n"));

            let for_loop = format!(
                "{indent}for ({offset_var} = 0; {offset_var} < {count_ident}; {offset_var}++) {{\n\
                 {inner_indent}{ptr_var} = &{pool_name}[{offset_var}];\n\
                 {final_middle}\
                 {indent}}}"
            );

            // Rebuild function body with updated local decl and `for` loop.
            let mut new_fn_body = String::with_capacity(fn_body.len() + 64);
            if decl_s < replace_start {
                new_fn_body.push_str(&fn_body[..decl_s]);
                new_fn_body.push_str(&format!("{type_name} *{ptr_var};"));
                new_fn_body.push_str(&fn_body[decl_e..replace_start]);
                new_fn_body.push_str(&for_loop);
                new_fn_body.push_str(&fn_body[close_b + 1..]);
            } else {
                continue;
            }

            // Rebuild full source with struct typedef + retyped extern pool pointer.
            let mut new_src = String::with_capacity(src.len() + struct_def.len() + 128);
            if ext_end <= fn_open {
                new_src.push_str(&src[..ext_start]);
                new_src.push_str(&struct_def);
                new_src.push_str(&format!("extern {type_name} *{pool_name};"));
                new_src.push_str(&src[ext_end..fn_open + 1]);
                new_src.push_str(&new_fn_body);
                new_src.push_str(&src[fn_close..]);
            } else {
                continue;
            }

            if new_src != src && !out_variants.contains(&new_src) {
                out_variants.push(new_src);
            }
        }
    }

    out_variants
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let func_name: String = name.iter().collect();
    let mut out: Vec<(Text, Text)> = Vec::new();

    for cand in rewrite_once(&src, &func_name) {
        let t = cs(&cand);
        if t != source && !out.iter().any(|(_, existing)| *existing == t) {
            out.push((cs(FAMILY), t));
        }
    }
    if let Some(open) = unfence(source, name) {
        let open_s: String = open.iter().collect();
        for cand in rewrite_once(&open_s, &func_name) {
            let t = cs(&cand);
            if t != source && !out.iter().any(|(_, existing)| *existing == t) {
                out.push((cs(FAMILY), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_byte_offset_struct_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPRITE_LOOP_BEST: &str = r#"s32 func_80233EA0(void *);
s32 func_8023A700(s32 *);
s32 func_8023CBF0(s32 *);
extern s32 gDisplayListPtr;
extern u16 gSprtCount;
extern s32 gSpritePool;
void func_8023403C(void)
{
  s32 i;
  u8 *p;
  func_8023CBF0(&gDisplayListPtr);
  i = 0;
  if (gSprtCount > 0) {
    do {
      p = (u8 *)(i + gSpritePool);
      if (p[0] == 0 || p[2] == 0) {
      } else if (*(u16 *)(p + 0xC) == 0xFFF) {
      } else {
        func_80233EA0(p);
      }
      i += 0x64;
    } while (i < (((((gSprtCount << 2) - gSprtCount) << 3) + gSprtCount) << 2));
  }
  func_8023A700(&gDisplayListPtr);
  gDisplayListPtr -= 8;
}
"#;

    #[test]
    fn rewrites_shift_add_bound_and_skip_arms_to_struct_for_loop() {
        let v = variants(&cs(SPRITE_LOOP_BEST), &cs("func_8023403C"));
        assert_eq!(v.len(), 1, "expected 1 variant, got {}", v.len());
        assert_eq!(v[0].0, cs(FAMILY));
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("typedef struct {"), "{out}");
        assert!(out.contains("u8 f_0;"), "{out}");
        assert!(out.contains("u8 f_2;"), "{out}");
        assert!(out.contains("u16 f_12;"), "{out}");
        assert!(out.contains("u8 pad_E[0x56];"), "{out}");
        assert!(
            out.contains("extern __repair_rec_gSpritePool_t *gSpritePool;"),
            "{out}"
        );
        assert!(
            out.contains("__repair_rec_gSpritePool_t *p;"),
            "{out}"
        );
        assert!(out.contains("for (i = 0; i < gSprtCount; i++) {"), "{out}");
        assert!(out.contains("p = &gSpritePool[i];"), "{out}");
        assert!(out.contains("if (p->f_0 == 0 || p->f_2 == 0) {"), "{out}");
        assert!(out.contains("if (p->f_12 == 0xFFF) {"), "{out}");
        assert!(out.contains("continue;"), "{out}");
        assert!(out.contains("func_80233EA0(p);"), "{out}");
        assert!(!out.contains("while ("), "{out}");
    }

    #[test]
    fn rewrites_plain_mul_bound_without_skip_chain() {
        let src = r#"void draw(void *);
extern u16 gCount;
extern u8 *gPool;
void f(void) {
  s32 i;
  u8 *p;
  if (gCount > 0) {
    i = 0;
    do {
      p = (u8 *)(gPool + i);
      if (*(s16 *)(p + 4) != 0) {
        draw(p);
      }
      i += 0x20;
    } while (i < gCount * 0x20);
  }
}
"#;
        let v = variants(&cs(src), &cs("f"));
        assert_eq!(v.len(), 1, "expected 1 variant, got {}", v.len());
        let out: String = v[0].1.iter().collect();
        assert!(out.contains("for (i = 0; i < gCount; i++) {"), "{out}");
        assert!(out.contains("p = &gPool[i];"), "{out}");
        assert!(out.contains("if (p->f_4 != 0) {"), "{out}");
        assert!(out.contains("u8 pad_6[0x1A];"), "{out}");
    }

    #[test]
    fn skips_when_bound_does_not_match_stride() {
        let src = r#"void draw(void *);
extern u16 gCount;
extern s32 gPool;
void f(void) {
  s32 i;
  u8 *p;
  i = 0;
  if (gCount > 0) {
    do {
      p = (u8 *)(i + gPool);
      if (p[0] != 0) {
        draw(p);
      }
      i += 0x64;
    } while (i < gCount * 0x60);
  }
}
"#;
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }

    #[test]
    fn skips_when_offset_var_used_in_body() {
        let src = r#"void draw(void *, s32);
extern u16 gCount;
extern s32 gPool;
void f(void) {
  s32 i;
  u8 *p;
  i = 0;
  if (gCount > 0) {
    do {
      p = (u8 *)(i + gPool);
      if (p[0] != 0) {
        draw(p, i);
      }
      i += 0x20;
    } while (i < gCount * 0x20);
  }
}
"#;
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
