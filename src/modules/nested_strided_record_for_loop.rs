//! Rust-only repair: nested strided-record `do`/`while` cursor loops with a byte-stepped inner
//! loop, rewritten as a typed struct array and natural `for` loops.
//!
//! Under IDO 7.1 (`-O2 -mips2`), a function iterating `for (i = 0; i < N; i++)` over
//! `arg0->rows[i]` with an inner `for (j = 0; j <= arg0->rows[i].count; j++)` over an `s16` or
//! `s32` member array is emitted by m2c with a parallel byte cursor (`p = arg0; ... p += STRIDE;`),
//! a guarded byte-stepped inner loop (`if (count >= 0) { off = 0; do { ... off += 2; } while
//! ((count * 2) >= off); }`), and sometimes a non-strength-reduced row expression
//! (`arg0 + ((i * 29) << 1) + off`). Even with `do { } while (0)` fences the raw pointer form
//! stalls near 0 (e.g. score 15 from 3 temp-register diffs because `$v0` is allocated before
//! `$t0..$t3`). Rewriting back to a typed record array (`__repair_obj_t` / `__repair_row_t`) and
//! natural nested `for` loops lets IDO strength-reduce the outer and inner accesses itself and
//! matches byte-identically (15 -> 0, plain 1554 -> 0 on an N64 text-row renderer) with zero
//! scaffolding.

use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_strided_record_for_loop",
    families: &["nested_strided_record_for_loop"],
    needs: &["source", "name"],
    order: 168,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "nested_strided_record_for_loop";

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn size_of_type(ty: &str) -> Option<usize> {
    match ty.trim() {
        "u8" | "s8" | "char" => Some(1),
        "u16" | "s16" => Some(2),
        "u32" | "s32" | "f32" | "int" | "M2C_UNK" => Some(4),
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

/// Evaluate a constant-factor scaling of `ctr`, such as `ctr * 0x3A`, `(ctr * 29) << 1`,
/// `((ctr * 29) << 1)`, or `(ctr << 1) * 29`. Returns the integer multiplier if valid.
fn eval_ctr_multiplier(expr: &str, ctr: &str) -> Option<usize> {
    let e = strip_outer_parens(expr);
    if e == ctr {
        return Some(1);
    }
    // Find top-level `<<` or `*` (right-to-left for left-associative ops).
    let mut depth = 0i32;
    let bytes = e.as_bytes();
    let mut shift_pos = None;
    let mut mul_pos = None;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'<' if depth == 0 && i + 1 < bytes.len() && bytes[i + 1] == b'<' => {
                shift_pos = Some(i);
            }
            b'*' if depth == 0 => {
                mul_pos = Some(i);
            }
            _ => {}
        }
    }
    if let Some(p) = shift_pos {
        let lhs = eval_ctr_multiplier(&e[..p], ctr)?;
        let rhs = parse_int(&e[p + 2..])?;
        if rhs < 16 {
            return lhs.checked_shl(rhs as u32);
        }
        return None;
    }
    if let Some(p) = mul_pos {
        let l = &e[..p];
        let r = &e[p + 1..];
        if let Some(k) = parse_int(r) {
            return eval_ctr_multiplier(l, ctr)?.checked_mul(k);
        }
        if let Some(k) = parse_int(l) {
            return eval_ctr_multiplier(r, ctr)?.checked_mul(k);
        }
    }
    None
}

/// Strip `do { ... } while (0);` fences inside a code string.
fn strip_do_while_zero_fences(input: &str) -> String {
    let mut s = input.to_string();
    loop {
        let mut changed = false;
        let mut search_from = 0;
        while let Some(rel) = s[search_from..].find("do") {
            let pos = search_from + rel;
            let before_ok = pos == 0 || !is_ident(s[..pos].chars().next_back().unwrap());
            let after_do = pos + 2;
            let after_ok = after_do < s.len() && !is_ident(s[after_do..].chars().next().unwrap());
            if !before_ok || !after_ok {
                search_from = after_do;
                continue;
            }
            let rest = &s[after_do..];
            let ws = rest.len() - rest.trim_start().len();
            let brace_pos = after_do + ws;
            if !s[brace_pos..].starts_with('{') {
                search_from = after_do;
                continue;
            }
            let Some(close_brace) = find_matching(&s, brace_pos, '{', '}') else {
                search_from = after_do;
                continue;
            };
            let after_brace = &s[close_brace + 1..];
            let trimmed = after_brace.trim_start();
            let ws2 = after_brace.len() - trimmed.len();
            if !trimmed.starts_with("while") {
                search_from = brace_pos + 1;
                continue;
            }
            let after_while = close_brace + 1 + ws2 + 5;
            let after_while_trimmed = s[after_while..].trim_start();
            let ws3 = s[after_while..].len() - after_while_trimmed.len();
            let lparen = after_while + ws3;
            if !s[lparen..].starts_with('(') {
                search_from = brace_pos + 1;
                continue;
            }
            let Some(rparen) = find_matching(&s, lparen, '(', ')') else {
                search_from = brace_pos + 1;
                continue;
            };
            let cond = strip_outer_parens(&s[lparen + 1..rparen]);
            if cond != "0" {
                search_from = brace_pos + 1;
                continue;
            }
            let after_rparen = &s[rparen + 1..];
            let semi_ws = after_rparen.len() - after_rparen.trim_start().len();
            let semi_pos = rparen + 1 + semi_ws;
            if !s[semi_pos..].starts_with(';') {
                search_from = brace_pos + 1;
                continue;
            }
            let inner = s[brace_pos + 1..close_brace].trim().to_string();
            s.replace_range(pos..=semi_pos, &inner);
            changed = true;
            break;
        }
        if !changed {
            break;
        }
    }
    s
}

/// Strip redundant `{ stmt; }` wrappers (e.g. from `plain_best.py` opening `do {} while (0)`).
fn strip_redundant_single_blocks(input: &str) -> String {
    let mut s = input.to_string();
    loop {
        let mut changed = false;
        let bytes = s.as_bytes();
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'{' {
                // Only strip if the previous non-whitespace char is `{`, `;`, or `}` (not `)`, `else`, `do`).
                let prev = s[..i].trim_end();
                let standalone = prev.ends_with('{') || prev.ends_with(';') || prev.ends_with('}');
                if standalone {
                    if let Some(close) = find_matching(&s, i, '{', '}') {
                        let inner = s[i + 1..close].trim();
                        if !inner.is_empty() && !inner.contains('{') {
                            let repl = inner.to_string();
                            s.replace_range(i..=close, &repl);
                            changed = true;
                            break;
                        }
                    }
                }
            }
            i += 1;
        }
        if !changed {
            break;
        }
    }
    s
}

#[derive(Clone, Debug)]
struct FieldInfo {
    ty: String,
    size: usize,
    is_array: bool,
}

#[derive(Clone, Debug)]
struct AccessHit {
    start: usize,
    end: usize,
    ty: String,
    size: usize,
    offset: usize,
    is_array: bool,
}

/// Find raw pointer accesses of the forms:
/// - `(*(T *)((s8 *)CUR + OFF))` or `*(T *)((s8 *)CUR + OFF)`
/// - `(*(T *)((s8 *)(CUR + INNER) + OFF))`
/// - `(*(T *)((s8 *)(PARAM + scaled(CTR) + INNER) + OFF))`
/// (with `s8 *` / `u8 *` / `char *`).
fn find_raw_accesses(
    body: &str,
    cur: &str,
    param: &str,
    ctr: &str,
    inner: &str,
    stride: usize,
) -> Vec<AccessHit> {
    let mut hits = Vec::new();
    let bytes = body.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let wrapped = bytes[i] == b'(' && body[i + 1..].trim_start().starts_with('*');
        let star_pos = if wrapped {
            let ws = body[i + 1..].len() - body[i + 1..].trim_start().len();
            i + 1 + ws
        } else if bytes[i] == b'*' {
            i
        } else {
            i += 1;
            continue;
        };
        let after_star = body[star_pos + 1..].trim_start();
        let ws1 = body[star_pos + 1..].len() - after_star.len();
        let cast_open = star_pos + 1 + ws1;
        if !body[cast_open..].starts_with('(') {
            i += 1;
            continue;
        }
        let Some(cast_close) = find_matching(body, cast_open, '(', ')') else {
            i += 1;
            continue;
        };
        let cast_inner = body[cast_open + 1..cast_close].trim();
        let Some(ty_raw) = cast_inner.strip_suffix('*') else {
            i += 1;
            continue;
        };
        let ty = ty_raw.trim();
        let Some(size) = size_of_type(ty) else {
            i += 1;
            continue;
        };
        let after_cast = body[cast_close + 1..].trim_start();
        let ws2 = body[cast_close + 1..].len() - after_cast.len();
        let expr_open = cast_close + 1 + ws2;
        if !body[expr_open..].starts_with('(') {
            i += 1;
            continue;
        }
        let Some(expr_close) = find_matching(body, expr_open, '(', ')') else {
            i += 1;
            continue;
        };
        let hit_end = if wrapped {
            let after_expr = body[expr_close + 1..].trim_start();
            let ws3 = body[expr_close + 1..].len() - after_expr.len();
            let outer_close = expr_close + 1 + ws3;
            if body[outer_close..].starts_with(')') {
                outer_close + 1
            } else {
                i += 1;
                continue;
            }
        } else {
            expr_close + 1
        };

        let addr = body[expr_open + 1..expr_close].trim();
        if let Some((offset, is_array)) = parse_addr_expr(addr, cur, param, ctr, inner, stride) {
            hits.push(AccessHit {
                start: i,
                end: hit_end,
                ty: ty.to_string(),
                size,
                offset,
                is_array,
            });
            i = hit_end;
            continue;
        }
        i += 1;
    }
    hits
}

/// Split an expression on top-level `+` operators.
fn split_top_level_plus(expr: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (i, ch) in expr.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            '+' if depth == 0 => {
                parts.push(expr[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(expr[start..].trim());
    parts
}

/// Strip a leading byte-pointer cast `(s8 *)`, `(u8 *)`, or `(char *)`.
fn strip_byte_cast(s: &str) -> &str {
    let t = s.trim();
    if t.starts_with('(') {
        if let Some(close) = find_matching(t, 0, '(', ')') {
            let inside = t[1..close].trim();
            if let Some(base) = inside.strip_suffix('*') {
                if matches!(base.trim(), "s8" | "u8" | "char") {
                    return t[close + 1..].trim();
                }
            }
        }
    }
    t
}

fn parse_addr_expr(
    addr: &str,
    cur: &str,
    param: &str,
    ctr: &str,
    inner: &str,
    stride: usize,
) -> Option<(usize, bool)> {
    let top_parts = split_top_level_plus(addr);
    if top_parts.len() < 2 {
        return None;
    }
    let last = strip_outer_parens(top_parts[top_parts.len() - 1]);
    let offset = parse_int(last)?;

    // Flatten the remaining left-hand sum terms (stripping byte-pointer casts and outer parens).
    let mut terms = Vec::new();
    for p in &top_parts[..top_parts.len() - 1] {
        let stripped = strip_outer_parens(strip_byte_cast(p));
        for sub in split_top_level_plus(stripped) {
            terms.push(strip_outer_parens(strip_byte_cast(sub)));
        }
    }

    if terms.len() == 1 && terms[0] == cur {
        return Some((offset, false));
    }
    if terms.len() == 2 {
        if (terms[0] == cur && terms[1] == inner) || (terms[1] == cur && terms[0] == inner) {
            return Some((offset, true));
        }
    }
    if terms.len() == 3 {
        let mut saw_param = false;
        let mut saw_inner = false;
        let mut saw_stride = false;
        for &t in &terms {
            if !saw_param && t == param {
                saw_param = true;
            } else if !saw_inner && t == inner {
                saw_inner = true;
            } else if !saw_stride && eval_ctr_multiplier(t, ctr) == Some(stride) {
                saw_stride = true;
            } else {
                return None;
            }
        }
        if saw_param && saw_inner && saw_stride {
            return Some((offset, true));
        }
    }
    None
}

struct OuterLoopInfo {
    /// Start of the `CTR = 0;` / `CUR = PARAM;` pair before `do {`
    init_start: usize,
    /// End of the `while (...);` statement
    loop_end: usize,
    /// Body inside `do { ... }` (excluding trailing step statements)
    body_text: String,
    ctr: String,
    cur: String,
    param: String,
    limit: usize,
    stride: usize,
}

fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    let eq = s.find('=')?;
    if s[eq..].starts_with("==") || (eq > 0 && matches!(s.as_bytes()[eq - 1], b'+' | b'-' | b'!' | b'<' | b'>')) {
        return None;
    }
    let lhs = s[..eq].trim();
    let rhs = s[eq + 1..].trim();
    if lhs.chars().all(is_ident) && !lhs.is_empty() && !rhs.is_empty() {
        Some((lhs, rhs))
    } else {
        None
    }
}

fn parse_plus_eq(stmt: &str) -> Option<(&str, usize)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some(lhs) = s.strip_suffix("++") {
        let lhs = lhs.trim();
        if lhs.chars().all(is_ident) && !lhs.is_empty() {
            return Some((lhs, 1));
        }
    }
    let peq = s.find("+=")?;
    let lhs = s[..peq].trim();
    let rhs = parse_int(&s[peq + 2..])?;
    if lhs.chars().all(is_ident) && !lhs.is_empty() {
        Some((lhs, rhs))
    } else {
        None
    }
}

/// Return the previous statement ending before `end` (in `body`), as `(start, slice)`.
fn prev_statement(body: &str, end: usize) -> Option<(usize, &str)> {
    let trimmed = body[..end].trim_end();
    if !trimmed.ends_with(';') {
        return None;
    }
    let semi_idx = trimmed.len() - 1;
    let mut start = semi_idx;
    while start > 0 {
        let ch = trimmed.as_bytes()[start - 1];
        if ch == b';' || ch == b'{' || ch == b'}' {
            break;
        }
        start -= 1;
    }
    let stmt = trimmed[start..=semi_idx].trim();
    let ws = trimmed[start..=semi_idx].len() - trimmed[start..=semi_idx].trim_start().len();
    Some((start + ws, stmt))
}

fn find_outer_loop(body: &str, ptr_params: &[String]) -> Option<OuterLoopInfo> {
    let mut search = 0;
    while let Some(rel) = body[search..].find("do") {
        let do_pos = search + rel;
        let before_ok = do_pos == 0 || !is_ident(body[..do_pos].chars().next_back().unwrap());
        let after_do = do_pos + 2;
        let after_ok = after_do < body.len() && !is_ident(body[after_do..].chars().next().unwrap());
        if !before_ok || !after_ok {
            search = after_do;
            continue;
        }
        let ws = body[after_do..].len() - body[after_do..].trim_start().len();
        let brace = after_do + ws;
        if !body[brace..].starts_with('{') {
            search = after_do;
            continue;
        }
        let Some(close_brace) = find_matching(body, brace, '{', '}') else {
            search = after_do;
            continue;
        };
        let after_brace = body[close_brace + 1..].trim_start();
        let ws2 = body[close_brace + 1..].len() - after_brace.len();
        if !after_brace.starts_with("while") {
            search = brace + 1;
            continue;
        }
        let after_while = close_brace + 1 + ws2 + 5;
        let ws3 = body[after_while..].len() - body[after_while..].trim_start().len();
        let lparen = after_while + ws3;
        if !body[lparen..].starts_with('(') {
            search = brace + 1;
            continue;
        }
        let Some(rparen) = find_matching(body, lparen, '(', ')') else {
            search = brace + 1;
            continue;
        };
        let cond = strip_outer_parens(&body[lparen + 1..rparen]);
        let after_rparen = body[rparen + 1..].trim_start();
        let ws4 = body[rparen + 1..].len() - after_rparen.len();
        let semi = rparen + 1 + ws4;
        if !body[semi..].starts_with(';') {
            search = brace + 1;
            continue;
        }

        // Parse `CTR != LIMIT` or `CTR < LIMIT`.
        let (ctr_cond, limit) = if let Some((l, r)) = cond.split_once("!=") {
            let Some(lim) = parse_int(r) else {
                search = brace + 1;
                continue;
            };
            (l.trim(), lim)
        } else if let Some((l, r)) = cond.split_once('<') {
            if r.starts_with('=') {
                search = brace + 1;
                continue;
            }
            let Some(lim) = parse_int(r) else {
                search = brace + 1;
                continue;
            };
            (l.trim(), lim)
        } else {
            search = brace + 1;
            continue;
        };

        // Check two preceding statements: `CTR = 0;` and `CUR = PARAM;` (in either order).
        let Some((s2_start, s2)) = prev_statement(body, do_pos) else {
            search = brace + 1;
            continue;
        };
        let Some((s1_start, s1)) = prev_statement(body, s2_start) else {
            search = brace + 1;
            continue;
        };
        let (Some((l1, r1)), Some((l2, r2))) = (parse_simple_assign(s1), parse_simple_assign(s2)) else {
            search = brace + 1;
            continue;
        };
        let (cur, param) = if l1 == ctr_cond && r1 == "0" && ptr_params.iter().any(|p| p == r2) {
            (l2.to_string(), r2.to_string())
        } else if l2 == ctr_cond && r2 == "0" && ptr_params.iter().any(|p| p == r1) {
            (l1.to_string(), r1.to_string())
        } else {
            search = brace + 1;
            continue;
        };

        // Check last two statements inside `do { ... }`: `CTR += 1;` and `CUR += STRIDE;` (in either order).
        let inner_body = &body[brace + 1..close_brace];
        let Some((t2_start, t2)) = prev_statement(inner_body, inner_body.len()) else {
            search = brace + 1;
            continue;
        };
        let Some((t1_start, t1)) = prev_statement(inner_body, t2_start) else {
            search = brace + 1;
            continue;
        };
        let (Some((tl1, tv1)), Some((tl2, tv2))) = (parse_plus_eq(t1), parse_plus_eq(t2)) else {
            search = brace + 1;
            continue;
        };
        let stride = if tl1 == ctr_cond && tv1 == 1 && tl2 == cur && tv2 > 1 {
            tv2
        } else if tl2 == ctr_cond && tv2 == 1 && tl1 == cur && tv1 > 1 {
            tv1
        } else {
            search = brace + 1;
            continue;
        };

        return Some(OuterLoopInfo {
            init_start: s1_start,
            loop_end: semi + 1,
            body_text: inner_body[..t1_start].to_string(),
            ctr: ctr_cond.to_string(),
            cur,
            param,
            limit,
            stride,
        });
    }
    None
}

struct InnerLoopInfo {
    if_start: usize,
    if_end: usize,
    bound_expr: String,
    inner_var: String,
    elem_size: usize,
    inner_body: String,
}

fn find_inner_loop(outer_body: &str) -> Option<InnerLoopInfo> {
    let mut search = 0;
    while let Some(rel) = outer_body[search..].find("if") {
        let if_pos = search + rel;
        let before_ok = if_pos == 0 || !is_ident(outer_body[..if_pos].chars().next_back().unwrap());
        let after_if = if_pos + 2;
        let after_ok = after_if < outer_body.len() && !is_ident(outer_body[after_if..].chars().next().unwrap());
        if !before_ok || !after_ok {
            search = after_if;
            continue;
        }
        let ws = outer_body[after_if..].len() - outer_body[after_if..].trim_start().len();
        let lp = after_if + ws;
        if !outer_body[lp..].starts_with('(') {
            search = after_if;
            continue;
        }
        let Some(rp) = find_matching(outer_body, lp, '(', ')') else {
            search = after_if;
            continue;
        };
        let cond = strip_outer_parens(&outer_body[lp + 1..rp]);
        let Some((bound_lhs, bound_rhs)) = cond.split_once(">=") else {
            search = rp + 1;
            continue;
        };
        if bound_rhs.trim() != "0" {
            search = rp + 1;
            continue;
        }
        let bound_expr = bound_lhs.trim().to_string();

        let ws2 = outer_body[rp + 1..].len() - outer_body[rp + 1..].trim_start().len();
        let if_brace = rp + 1 + ws2;
        if !outer_body[if_brace..].starts_with('{') {
            search = rp + 1;
            continue;
        }
        let Some(if_close) = find_matching(outer_body, if_brace, '{', '}') else {
            search = rp + 1;
            continue;
        };
        let block = outer_body[if_brace + 1..if_close].trim();

        // Expect `INNER = 0; do { ... INNER += ELEM_SIZE; } while (...);`
        let Some(semi1) = block.find(';') else {
            search = if_brace + 1;
            continue;
        };
        let Some((inner_var, init_val)) = parse_simple_assign(&block[..=semi1]) else {
            search = if_brace + 1;
            continue;
        };
        if init_val != "0" {
            search = if_brace + 1;
            continue;
        }
        let after_init = block[semi1 + 1..].trim_start();
        if !after_init.starts_with("do") {
            search = if_brace + 1;
            continue;
        }
        let after_do = after_init[2..].trim_start();
        if !after_do.starts_with('{') {
            search = if_brace + 1;
            continue;
        }
        let Some(do_close) = find_matching(after_do, 0, '{', '}') else {
            search = if_brace + 1;
            continue;
        };
        let after_do_brace = after_do[do_close + 1..].trim_start();
        if !after_do_brace.starts_with("while") {
            search = if_brace + 1;
            continue;
        }
        let after_while = after_do_brace[5..].trim_start();
        if !after_while.starts_with('(') {
            search = if_brace + 1;
            continue;
        }
        let Some(w_close) = find_matching(after_while, 0, '(', ')') else {
            search = if_brace + 1;
            continue;
        };
        let trailing = after_while[w_close + 1..].trim();
        if trailing != ";" {
            search = if_brace + 1;
            continue;
        }
        let inner_do_body = &after_do[1..do_close];
        let Some((step_start, step_stmt)) = prev_statement(inner_do_body, inner_do_body.len()) else {
            search = if_brace + 1;
            continue;
        };
        let Some((step_var, elem_size)) = parse_plus_eq(step_stmt) else {
            search = if_brace + 1;
            continue;
        };
        if step_var != inner_var || !matches!(elem_size, 2 | 4) {
            search = if_brace + 1;
            continue;
        }

        // Verify while condition matches `(BOUND * ELEM_SIZE) >= INNER` or `INNER <= (BOUND * ELEM_SIZE)`.
        let wcond = strip_outer_parens(&after_while[1..w_close]);
        let scaled_ok = if let Some((l, r)) = wcond.split_once(">=") {
            r.trim() == inner_var && matches_scaled_bound(l, &bound_expr, elem_size)
        } else if let Some((l, r)) = wcond.split_once("<=") {
            l.trim() == inner_var && matches_scaled_bound(r, &bound_expr, elem_size)
        } else {
            false
        };
        if !scaled_ok {
            search = if_brace + 1;
            continue;
        }

        return Some(InnerLoopInfo {
            if_start: if_pos,
            if_end: if_close + 1,
            bound_expr,
            inner_var: inner_var.to_string(),
            elem_size,
            inner_body: inner_do_body[..step_start].to_string(),
        });
    }
    None
}

fn matches_scaled_bound(expr: &str, bound_expr: &str, elem_size: usize) -> bool {
    let e = strip_outer_parens(expr);
    let b = strip_outer_parens(bound_expr);
    if let Some((l, r)) = e.rsplit_once('*') {
        if parse_int(r) == Some(elem_size) && strip_outer_parens(l) == b {
            return true;
        }
    }
    if elem_size == 2 {
        if let Some((l, r)) = e.rsplit_once("<<") {
            if parse_int(r) == Some(1) && strip_outer_parens(l) == b {
                return true;
            }
        }
    } else if elem_size == 4 {
        if let Some((l, r)) = e.rsplit_once("<<") {
            if parse_int(r) == Some(2) && strip_outer_parens(l) == b {
                return true;
            }
        }
    }
    false
}

/// Extract pointer parameter names and their spans in the function header.
fn extract_ptr_params(header: &str) -> Vec<(String, usize, usize)> {
    let Some(lp) = header.find('(') else { return vec![] };
    let Some(rp) = find_matching(header, lp, '(', ')') else { return vec![] };
    let params_str = &header[lp + 1..rp];
    let mut out = Vec::new();
    let mut offset = lp + 1;
    for part in params_str.split(',') {
        let trimmed = part.trim();
        let leading = part.len() - part.trim_start().len();
        let start = offset + leading;
        let end = start + trimmed.len();
        if let Some(star) = trimmed.rfind('*') {
            let name = trimmed[star + 1..].trim();
            if !name.is_empty() && name.chars().all(is_ident) {
                out.push((name.to_string(), start, end));
            }
        }
        offset += part.len() + 1;
    }
    out
}

/// Remove a local pointer declaration `T *cur;` from the function body prefix.
fn drop_cursor_decl(prefix: &str, cur: &str) -> Option<String> {
    let mut out = String::new();
    let mut removed = false;
    for line in prefix.split_inclusive('\n') {
        let t = line.trim();
        if !removed && t.ends_with(';') {
            let no_semi = t[..t.len() - 1].trim();
            if let Some(star) = no_semi.rfind('*') {
                let name = no_semi[star + 1..].trim();
                let ty = no_semi[..star].trim();
                if name == cur && matches!(ty, "char" | "s8" | "u8" | "void") {
                    removed = true;
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    if removed { Some(out) } else { None }
}

fn rewrite_body_accesses(
    text: &str,
    hits: &[AccessHit],
    param: &str,
    ctr: &str,
    inner: &str,
    base_off: usize,
) -> String {
    let mut out = text.to_string();
    for h in hits.iter().rev() {
        let rel = h.offset - base_off;
        let repl = if h.is_array {
            format!("{param}->rows[{ctr}].a_{rel:X}[{inner}]")
        } else {
            format!("{param}->rows[{ctr}].f_{rel:X}")
        };
        out.replace_range(h.start..h.end, &repl);
    }
    out
}

fn build_struct_defs(
    fields: &BTreeMap<usize, FieldInfo>,
    base_off: usize,
    stride: usize,
    limit: usize,
) -> Option<String> {
    let mut row_body = String::new();
    let offsets: Vec<usize> = fields.keys().copied().collect();
    let mut cursor = 0usize;
    for (idx, &rel) in offsets.iter().enumerate() {
        if rel < cursor {
            return None;
        }
        if rel > cursor {
            row_body.push_str(&format!("    u8 pad_{cursor:X}[0x{:X}];\n", rel - cursor));
            cursor = rel;
        }
        let info = &fields[&rel];
        if info.is_array {
            let next_off = if idx + 1 < offsets.len() { offsets[idx + 1] } else { stride };
            let span = next_off.checked_sub(rel)?;
            if span < info.size || span % info.size != 0 {
                return None;
            }
            let count = span / info.size;
            row_body.push_str(&format!("    {} a_{rel:X}[{count}];\n", info.ty));
            cursor = next_off;
        } else {
            row_body.push_str(&format!("    {} f_{rel:X};\n", info.ty));
            cursor = rel + info.size;
        }
    }
    if cursor > stride {
        return None;
    }
    if cursor < stride {
        row_body.push_str(&format!("    u8 pad_{cursor:X}[0x{:X}];\n", stride - cursor));
    }

    let mut defs = String::new();
    defs.push_str("typedef struct {\n");
    defs.push_str(&row_body);
    defs.push_str("} __repair_row_t;\n\n");
    defs.push_str("typedef struct {\n");
    if base_off > 0 {
        defs.push_str(&format!("    u8 pad_0[0x{base_off:X}];\n"));
    }
    defs.push_str(&format!("    __repair_row_t rows[{limit}];\n"));
    defs.push_str("} __repair_obj_t;\n\n");
    Some(defs)
}

fn rewrite(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let (fn_start, fn_end) = super::csource::find(source, name)?;
    let full: String = source.iter().collect();
    let fn_start_b = source[..fn_start].iter().map(|c| c.len_utf8()).sum::<usize>();
    let fn_end_b = source[..fn_end].iter().map(|c| c.len_utf8()).sum::<usize>();
    let fn_src = &full[fn_start_b..fn_end_b];

    let open_brace = fn_src.find('{')?;
    let header = &fn_src[..open_brace];
    let body = &fn_src[open_brace..];

    let ptr_params = extract_ptr_params(header);
    if ptr_params.is_empty() {
        return None;
    }
    let param_names: Vec<String> = ptr_params.iter().map(|(n, _, _)| n.clone()).collect();

    let outer = find_outer_loop(body, &param_names)?;
    let cleaned_outer_body = strip_redundant_single_blocks(&strip_do_while_zero_fences(&outer.body_text));
    let inner = find_inner_loop(&cleaned_outer_body)?;

    // Replace the inner loop inside `cleaned_outer_body` with a clean `for` loop first,
    // so every raw access (including the bound expression) is rewritten uniformly.
    let mut combined_outer = String::new();
    combined_outer.push_str(&cleaned_outer_body[..inner.if_start]);
    combined_outer.push_str(&format!(
        "for ({iv} = 0; {iv} <= {b}; {iv}++) {{\n{ib}\n}}",
        iv = inner.inner_var,
        b = inner.bound_expr,
        ib = inner.inner_body.trim()
    ));
    combined_outer.push_str(&cleaned_outer_body[inner.if_end..]);

    let hits = find_raw_accesses(
        &combined_outer,
        &outer.cur,
        &outer.param,
        &outer.ctr,
        &inner.inner_var,
        outer.stride,
    );
    if hits.is_empty() {
        return None;
    }

    let base_off = hits.iter().map(|h| h.offset).min()?;
    let mut fields: BTreeMap<usize, FieldInfo> = BTreeMap::new();
    for h in &hits {
        if h.offset < base_off || h.offset >= base_off + outer.stride {
            return None;
        }
        if h.is_array && h.size != inner.elem_size {
            return None;
        }
        let rel = h.offset - base_off;
        match fields.get_mut(&rel) {
            Some(existing) => {
                if existing.size != h.size {
                    return None;
                }
                existing.is_array |= h.is_array;
            }
            None => {
                fields.insert(
                    rel,
                    FieldInfo {
                        ty: h.ty.clone(),
                        size: h.size,
                        is_array: h.is_array,
                    },
                );
            }
        }
    }

    let rewritten_outer_body = rewrite_body_accesses(
        &combined_outer,
        &hits,
        &outer.param,
        &outer.ctr,
        &inner.inner_var,
        base_off,
    );

    // Ensure no stray references to `outer.cur` remain in the rewritten loop or outside it.
    if contains_ident(&rewritten_outer_body, &outer.cur) {
        return None;
    }
    let body_prefix = &body[..outer.init_start];
    let body_suffix = &body[outer.loop_end..];
    if contains_ident(body_suffix, &outer.cur) {
        return None;
    }
    let new_prefix = drop_cursor_decl(body_prefix, &outer.cur)?;
    if contains_ident(&new_prefix, &outer.cur) {
        return None;
    }

    let struct_defs = build_struct_defs(&fields, base_off, outer.stride, outer.limit)?;

    // Retype the matching parameter in `header`.
    let (_, p_start, p_end) = ptr_params.iter().find(|(n, _, _)| n == &outer.param)?;
    let mut new_header = header.to_string();
    new_header.replace_range(*p_start..*p_end, &format!("__repair_obj_t *{}", outer.param));

    let mut new_fn = String::new();
    new_fn.push_str(&struct_defs);
    new_fn.push_str(&new_header);
    new_fn.push_str(&new_prefix);
    new_fn.push_str(&format!(
        "for ({c} = 0; {c} < {lim}; {c}++) {{\n{ob}\n}}",
        c = outer.ctr,
        lim = outer.limit,
        ob = rewritten_outer_body.trim()
    ));
    new_fn.push_str(body_suffix);

    let mut result = String::with_capacity(full.len() + struct_defs.len() + 64);
    result.push_str(&full[..fn_start_b]);
    result.push_str(&new_fn);
    result.push_str(&full[fn_end_b..]);
    Some(cs(&result))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = vec![];
    if let Some(v) = rewrite(source, name) {
        if v != source {
            out.push((cs(FAMILY), v));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_strided_record_for_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_BEST: &str = r#"s32 helper_init();
s32 helper_done();
s32 draw_wide();
s32 draw_narrow();

void render_rows(u8 *arg0) {
    s32 var_s1;
    s32 var_s0;
    s32 var_s4;
    char *var_s2;

    helper_init();
    var_s4 = 0;
    var_s2 = arg0;
    do {
        if ((*(u8 *)((s8 *)var_s2 + 0x1DB)) != 0) {
            do { do { do { do { var_s1 = (*(s16 *)((s8 *)var_s2 + 0x1A4)); } while (0); } while (0); } while (0); } while (0);
            if ((*(s16 *)((s8 *)var_s2 + 0x1D8)) >= 0) {
                var_s0 = 0;
                do {
                    if ((*(u8 *)((s8 *)var_s2 + 0x1DA)) != 0) {
                        do { if ((*(s16 *)((s8 *)(arg0 + (((var_s4 * 29) << 1)) + var_s0) + 0x1A8)) != 0x5F) {
                            draw_narrow(arg0, var_s1, (*(s16 *)((s8 *)var_s2 + 0x1A6)), (*(s16 *)((s8 *)(var_s2 + var_s0) + 0x1A8)));
                        } var_s1 += 8; } while (0);
                    } else {
                        draw_wide(arg0, var_s1, (*(s16 *)((s8 *)var_s2 + 0x1A6)), (*(s16 *)((s8 *)(var_s2 + var_s0) + 0x1A8)));
                        var_s1 += 0x10;
                    }
                    var_s0 += 2;
                } while (((*(s16 *)((s8 *)var_s2 + 0x1D8)) * 2) >= var_s0);
            }
        }
        var_s4 += 1;
        var_s2 += 0x3A;
    } while (var_s4 != 6);
    helper_done();
}
"#;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, v)| v.iter().collect())
            .collect()
    }

    #[test]
    fn rewrites_nested_strided_cursor_loop_to_typed_struct_for_loops() {
        let v = run(SAMPLE_BEST, "render_rows");
        assert_eq!(v.len(), 1, "{v:?}");
        let out = &v[0];
        assert!(out.contains("typedef struct {"), "{out}");
        assert!(out.contains("s16 a_4[24];"), "{out}");
        assert!(out.contains("u8 pad_38[0x2];"), "{out}");
        assert!(out.contains("u8 pad_0[0x1A4];"), "{out}");
        assert!(out.contains("__repair_row_t rows[6];"), "{out}");
        assert!(out.contains("void render_rows(__repair_obj_t *arg0)"), "{out}");
        assert!(out.contains("for (var_s4 = 0; var_s4 < 6; var_s4++)"), "{out}");
        assert!(out.contains("for (var_s0 = 0; var_s0 <= arg0->rows[var_s4].f_34; var_s0++)"), "{out}");
        assert!(out.contains("if (arg0->rows[var_s4].a_4[var_s0] != 0x5F)"), "{out}");
        assert!(!out.contains("var_s2"), "{out}");
        assert!(!out.contains("while (0)"), "{out}");
    }

    #[test]
    fn rewrites_plain_brace_wrapped_variant_too() {
        let plain = SAMPLE_BEST
            .replace(
                "do { do { do { do { var_s1 = (*(s16 *)((s8 *)var_s2 + 0x1A4)); } while (0); } while (0); } while (0); } while (0);",
                "{ { { { var_s1 = (*(s16 *)((s8 *)var_s2 + 0x1A4)); } } } }",
            )
            .replace("do { if (", "{ if (")
            .replace("var_s1 += 8; } while (0);", "var_s1 += 8; }");
        let v = run(&plain, "render_rows");
        assert_eq!(v.len(), 1, "{v:?}");
        assert!(v[0].contains("for (var_s4 = 0; var_s4 < 6; var_s4++)"), "{}", v[0]);
        assert!(v[0].contains("arg0->rows[var_s4].a_4[var_s0]"), "{}", v[0]);
    }

    #[test]
    fn ignores_non_strided_loop() {
        let src = "void f(u8 *arg0) { s32 i = 0; do { arg0[i] = 0; i += 1; } while (i != 4); }\n";
        assert!(run(src, "f").is_empty());
    }
}
