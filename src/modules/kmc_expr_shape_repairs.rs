//! Rust-only repairs for seven expression and statement shapes observed in KMC/GCC N64 matches:
//!
//! 1. `bitwise_and_self_stage`: `a = b & a;` (or `a = (u32)b & (u32)a;`) staged through `b` (`b &= a; a = b;`)
//!    or a block-scoped temp (`{ s32 __and_tmp = b & a; a = __and_tmp; }`), fixing single-instruction regalloc diffs
//!    in button-edge detection `(cur ^ prev) & cur`.
//! 2. `const_mul_shift_factor`: `x * C` where `C = odd * 2^k` (`k >= 1`, `odd >= 3`) factored into `((x * odd) << k)`,
//!    plus reassociation of `((off + base) + x * C)` to `base + ((x * odd) << k) + off`.
//! 3. `indexed_offset_slot_local`: `base[idx * stride + off]` staged via a pointer local
//!    `u8 *__slot = base + idx * stride; ... __slot[off] ...`.
//! 4. `embedded_assign_first_use`: `x = expr; <stmt using x>` rewritten as `<stmt with first read of x as (x = expr)>`
//!    when `x` is also read later in the function.
//! 5. `flag_one_reset_decrement`: a local initialized to `1` (`x = 1;`) and reset to `0` (`x = 0;`) rewritten as `x -= 1;`.
//! 6. `binary_add_operands_stage_swap`: `dst = lhs + rhs;` with non-trivial operands staged into two locals and added
//!    in swapped order (`{ s32 __add_a = lhs; s32 __add_b = rhs; dst = __add_b + __add_a; }`).
//! 7. `argument_comma_multi_store`: two consecutive assignments `a = e1; b = e2;` immediately before `f(arg0, ..., argk);`
//!    (with `k >= 1` and `argk` referencing `b` or `a`) sunk into `f(arg0, ..., (a = e1, b = e2, argk));`.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "kmc_expr_shape_repairs",
    families: &[
        "bitwise_and_self_stage",
        "const_mul_shift_factor",
        "indexed_offset_slot_local",
        "embedded_assign_first_use",
        "flag_one_reset_decrement",
        "binary_add_operands_stage_swap",
        "argument_comma_multi_store",
        "add_self_stage_expr",
        "pointer_sum_u32_swap",
        "inline_two_use_ptr_temp",
        "adjacent_local_assign_swap",
        "u16_local_widen_u32",
        "loop_shared_diff_scratch",
        "guarded_clamp_ternary_store",
        "f32_mul_before_f64_stage",
        "arg_indexed_load_stmt_expr",
        "branch_chained_store_sink",
        "signed_bias_shift_to_div",
        "bitwise_or_zero_stage_swap",
        "define_addr_to_extern_array",
        "nested_if_and_chain",
        "param_tail_copy_split",
        "param_copy_local_elim",
        "indexed_struct_array_addu_flip",
        "const_global_loop_hoist",
        "branch_local_ptr_split",
        "addr_low_half_to_cast_and_read",
        "do_while_limit_to_u8_for",
    ],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const PER_FAMILY_LIMIT: usize = 6;

fn word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && s.chars().all(word)
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && !matches!(
            s,
            "if" | "else"
                | "for"
                | "while"
                | "do"
                | "switch"
                | "case"
                | "default"
                | "return"
                | "goto"
                | "break"
                | "continue"
                | "sizeof"
        )
}

fn text(s: &[char]) -> String {
    s.iter().collect()
}

fn skip_ws(s: &[char], mut i: usize) -> usize {
    while i < s.len() && s[i].is_whitespace() {
        i += 1;
    }
    i
}

fn match_delim(s: &[char], open: usize) -> Option<usize> {
    let oc = s[open];
    let cc = match oc {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        _ => return None,
    };
    let mut depth = 0usize;
    for i in open..s.len() {
        if s[i] == oc {
            depth += 1;
        } else if s[i] == cc {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn contains_ident(haystack: &str, ident: &str) -> bool {
    let chars: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return false;
    }
    let mut i = 0;
    while i + needle.len() <= chars.len() {
        if chars[i..i + needle.len()] == needle[..] {
            let left_ok = i == 0 || !word(chars[i - 1]);
            let right_ok = i + needle.len() == chars.len() || !word(chars[i + needle.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn count_ident(haystack: &str, ident: &str) -> usize {
    let chars: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return 0;
    }
    let mut count = 0;
    let mut i = 0;
    while i + needle.len() <= chars.len() {
        if chars[i..i + needle.len()] == needle[..] {
            let left_ok = i == 0 || !word(chars[i - 1]);
            let right_ok = i + needle.len() == chars.len() || !word(chars[i + needle.len()]);
            if left_ok && right_ok {
                count += 1;
                i += needle.len();
                continue;
            }
        }
        i += 1;
    }
    count
}

fn find_first_ident(haystack: &str, ident: &str) -> Option<(usize, usize)> {
    let chars: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return None;
    }
    for i in 0..=chars.len() - needle.len() {
        if chars[i..i + needle.len()] == needle[..] {
            let left_ok = i == 0 || !word(chars[i - 1]);
            let right_ok = i + needle.len() == chars.len() || !word(chars[i + needle.len()]);
            if left_ok && right_ok {
                let byte_start: usize = chars[..i].iter().map(|c| c.len_utf8()).sum();
                let byte_end: usize = chars[..i + needle.len()].iter().map(|c| c.len_utf8()).sum();
                return Some((byte_start, byte_end));
            }
        }
    }
    None
}

fn strip_cast_prefix(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        if t.starts_with('(') {
            let chars: Vec<char> = t.chars().collect();
            if let Some(close) = match_delim(&chars, 0) {
                let inside: String = chars[1..close].iter().collect();
                let rest: String = chars[close + 1..].iter().collect();
                let rest_trim = rest.trim();
                if !rest_trim.is_empty()
                    && (inside.contains("u8")
                        || inside.contains("s8")
                        || inside.contains("u16")
                        || inside.contains("s16")
                        || inside.contains("u32")
                        || inside.contains("s32")
                        || inside.contains("int")
                        || inside.contains("unsigned")
                        || inside.contains("short")
                        || inside.contains("char"))
                {
                    let byte_off: usize = chars[..=close].iter().map(|c| c.len_utf8()).sum();
                    t = t[byte_off..].trim();
                    continue;
                }
            }
        }
        break;
    }
    t
}

/// Split statements inside a function body into `(start, end)` char spans
/// (each span covers the statement text up to and including `;`, excluding leading whitespace).
fn simple_statements(
    clean: &[char],
    body_start: usize,
    body_end: usize,
    top_level_only: bool,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = body_start;
    let mut stmt_start: Option<usize> = None;
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut braces = 0usize;
    while i < body_end {
        let c = clean[i];
        if c == '(' {
            if stmt_start.is_none() {
                stmt_start = Some(i);
            }
            paren += 1;
        } else if c == ')' {
            paren = paren.saturating_sub(1);
        } else if c == '[' {
            if stmt_start.is_none() {
                stmt_start = Some(i);
            }
            bracket += 1;
        } else if c == ']' {
            bracket = bracket.saturating_sub(1);
        } else if c == '{' || c == '}' {
            if paren == 0 && bracket == 0 {
                braces = if c == '{' {
                    braces + 1
                } else {
                    braces.saturating_sub(1)
                };
                stmt_start = None;
            }
        } else if c == ';' && paren == 0 && bracket == 0 {
            if !top_level_only || braces == 0 {
                if let Some(st) = stmt_start {
                    out.push((st, i + 1));
                }
            }
            stmt_start = None;
        } else if !c.is_whitespace() {
            if stmt_start.is_none() {
                stmt_start = Some(i);
            }
        }
        i += 1;
    }
    out
}

fn line_indent(source: &[char], pos: usize) -> String {
    let mut line_start = pos;
    while line_start > 0 && source[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    text(&source[line_start..end])
}

fn replace_span(source: &[char], start: usize, end: usize, replacement: &str) -> Vec<char> {
    let mut out = Vec::with_capacity(source.len() + replacement.len());
    out.extend_from_slice(&source[..start]);
    out.extend(replacement.chars());
    out.extend_from_slice(&source[end..]);
    out
}

/// Split a top-level binary operator `op` (single char, not doubled like `&&` or `==` or `+=`).
fn split_top_level_binop(expr: &str, op: char) -> Option<(&str, &str)> {
    let chars: Vec<char> = expr.chars().collect();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut byte_idx = 0usize;
    for i in 0..chars.len() {
        let c = chars[i];
        match c {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            _ if c == op && paren == 0 && bracket == 0 => {
                let prev = if i > 0 { Some(chars[i - 1]) } else { None };
                let next = if i + 1 < chars.len() {
                    Some(chars[i + 1])
                } else {
                    None
                };
                if prev == Some(op) || next == Some(op) || next == Some('=') {
                    byte_idx += c.len_utf8();
                    continue;
                }
                if op == '+' && (prev.is_none() || matches!(prev, Some('(' | ',' | '=' | '+' | '-' | '*' | '/' | '&' | '|' | '^' | '?' | ':'))) {
                    byte_idx += c.len_utf8();
                    continue;
                }
                let lhs = expr[..byte_idx].trim();
                let rhs = expr[byte_idx + c.len_utf8()..].trim();
                if !lhs.is_empty() && !rhs.is_empty() {
                    return Some((lhs, rhs));
                }
            }
            _ => {}
        }
        byte_idx += c.len_utf8();
    }
    None
}

/// Parse `lhs = rhs;` where `lhs` is a simple identifier (no `==`, `!=`, `<=`, `>=`, `+=`, etc.).
fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let body = stmt.trim().strip_suffix(';')?.trim();
    let chars: Vec<char> = body.chars().collect();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut byte_idx = 0usize;
    for i in 0..chars.len() {
        let c = chars[i];
        match c {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '=' if paren == 0 && bracket == 0 => {
                let prev = if i > 0 { Some(chars[i - 1]) } else { None };
                let next = if i + 1 < chars.len() {
                    Some(chars[i + 1])
                } else {
                    None
                };
                if next == Some('=')
                    || matches!(
                        prev,
                        Some('=' | '!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
                    )
                {
                    return None;
                }
                let lhs = body[..byte_idx].trim();
                let rhs = body[byte_idx + 1..].trim();
                if is_ident(lhs) && !rhs.is_empty() {
                    return Some((lhs, rhs));
                }
                return None;
            }
            _ => {}
        }
        byte_idx += c.len_utf8();
    }
    None
}

fn parse_int_literal(s: &str) -> Option<u64> {
    let t = s.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else if !t.is_empty() && t.chars().all(|c| c.is_ascii_digit()) {
        t.parse::<u64>().ok()
    } else {
        None
    }
}

fn push_unique(
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
    family: &str,
    cand: Vec<char>,
    count: &mut usize,
) {
    if *count >= PER_FAMILY_LIMIT {
        return;
    }
    let key = format!("{family}\0{}", text(&cand));
    if seen.insert(key) {
        out.push((cs(family), cand));
        *count += 1;
    }
}

// 1. bitwise_and_self_stage
fn run_bitwise_and_self_stage(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((lhs, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        let Some((a_raw, b_raw)) = split_top_level_binop(rhs, '&') else {
            continue;
        };
        let a = strip_cast_prefix(a_raw);
        let b = strip_cast_prefix(b_raw);
        let other = if b == lhs && is_ident(a) && a != lhs {
            a
        } else if a == lhs && is_ident(b) && b != lhs {
            b
        } else {
            continue;
        };
        let indent = line_indent(source, st);
        // Variant A: other &= lhs; lhs = other;
        let rep_a = format!("{other} &= {lhs};\n{indent}{lhs} = {other};");
        push_unique(
            out,
            seen,
            "bitwise_and_self_stage",
            replace_span(source, st, en, &rep_a),
            &mut count,
        );
        // Variant B: { s32 __and_tmp = other & lhs; lhs = __and_tmp; }
        let rep_b = format!("{{ s32 __and_tmp = {other} & {lhs}; {lhs} = __and_tmp; }}");
        push_unique(
            out,
            seen,
            "bitwise_and_self_stage",
            replace_span(source, st, en, &rep_b),
            &mut count,
        );
    }
}

// 2. const_mul_shift_factor
fn run_const_mul_shift_factor(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let mut i = body_start;
    while i < body_end && count < PER_FAMILY_LIMIT {
        if clean[i] == '*' {
            let prev = if i > body_start { Some(clean[i - 1]) } else { None };
            let next = if i + 1 < body_end { Some(clean[i + 1]) } else { None };
            if prev == Some('/') || next == Some('=') || next == Some('/') {
                i += 1;
                continue;
            }
            // Scan left for identifier
            let mut l_end = i;
            while l_end > body_start && clean[l_end - 1].is_whitespace() {
                l_end -= 1;
            }
            let mut l_start = l_end;
            while l_start > body_start && word(clean[l_start - 1]) {
                l_start -= 1;
            }
            let lhs = text(&source[l_start..l_end]);
            // Scan right for integer literal
            let r_start = skip_ws(clean, i + 1);
            let mut r_end = r_start;
            while r_end < body_end && word(clean[r_end]) {
                r_end += 1;
            }
            let rhs = text(&source[r_start..r_end]);
            if is_ident(&lhs) {
                if let Some(val) = parse_int_literal(&rhs) {
                    if val >= 6 && val % 2 == 0 {
                        let shift = val.trailing_zeros();
                        let odd = val >> shift;
                        if odd >= 3 {
                            let factored = format!("(({lhs} * {odd}) << {shift})");
                            let cand = replace_span(source, l_start, r_end, &factored);
                            push_unique(out, seen, "const_mul_shift_factor", cand, &mut count);

                            // Also check for `((off + base) + lhs * C)` -> `base + ((lhs * odd) << shift) + off`
                            let mut plus_pos = l_start;
                            while plus_pos > body_start && clean[plus_pos - 1].is_whitespace() {
                                plus_pos -= 1;
                            }
                            if plus_pos > body_start && clean[plus_pos - 1] == '+' {
                                let mut close_p = plus_pos - 1;
                                while close_p > body_start && clean[close_p - 1].is_whitespace() {
                                    close_p -= 1;
                                }
                                if close_p > body_start && clean[close_p - 1] == ')' {
                                    // Find matching '(' backwards
                                    let mut depth = 0usize;
                                    let mut open_p = None;
                                    for j in (body_start..close_p).rev() {
                                        if clean[j] == ')' {
                                            depth += 1;
                                        } else if clean[j] == '(' {
                                            depth -= 1;
                                            if depth == 0 {
                                                open_p = Some(j);
                                                break;
                                            }
                                        }
                                    }
                                    if let Some(op) = open_p {
                                        let inside = text(&source[op + 1..close_p - 1]);
                                        if let Some((a, b)) = split_top_level_binop(&inside, '+') {
                                            if parse_int_literal(a).is_some() && is_ident(b) {
                                                let reordered =
                                                    format!("{b} + {factored} + {a}");
                                                let cand2 =
                                                    replace_span(source, op, r_end, &reordered);
                                                push_unique(
                                                    out,
                                                    seen,
                                                    "const_mul_shift_factor",
                                                    cand2,
                                                    &mut count,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

// 3. indexed_offset_slot_local
fn run_indexed_offset_slot_local(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let stmt_chars = &source[st..en];
        // Find `base[idx * stride + off]` inside the statement
        for i in 0..stmt_chars.len() {
            if stmt_chars[i] != '[' {
                continue;
            }
            let Some(close) = match_delim(stmt_chars, i) else {
                continue;
            };
            let mut b_start = i;
            while b_start > 0 && word(stmt_chars[b_start - 1]) {
                b_start -= 1;
            }
            let base = text(&stmt_chars[b_start..i]);
            if !is_ident(&base) {
                continue;
            }
            let inside = text(&stmt_chars[i + 1..close]);
            let Some((lhs, rhs)) = split_top_level_binop(&inside, '+') else {
                continue;
            };
            if parse_int_literal(rhs).is_none() || !lhs.contains('*') {
                continue;
            }
            let indent = line_indent(source, st);
            let mut new_stmt = String::new();
            new_stmt.push_str(&text(&stmt_chars[..b_start]));
            new_stmt.push_str("__slot[");
            new_stmt.push_str(rhs);
            new_stmt.push(']');
            new_stmt.push_str(&text(&stmt_chars[close + 1..]));
            let rep = format!("u8 *__slot = {base} + {lhs};\n{indent}{new_stmt}");
            push_unique(
                out,
                seen,
                "indexed_offset_slot_local",
                replace_span(source, st, en, &rep),
                &mut count,
            );
            break;
        }
    }
}

// 4. embedded_assign_first_use
fn run_embedded_assign_first_use(
    source: &[char],
    body_end: usize,
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for w in stmts.windows(2) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        // Must be adjacent (only whitespace between them)
        if !source[en1..st2].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let Some((var, rhs)) = parse_simple_assign(&s1) else {
            continue;
        };
        if contains_ident(rhs, var) {
            continue;
        }
        // Check var is used in s2 (on RHS if s2 is an assignment) and also used later in body
        let after = text(&source[en2..body_end]);
        if !contains_ident(&after, var) {
            continue;
        }
        if count_ident(&s2, var) != 1 {
            continue;
        }
        let Some((b_start, b_end)) = find_first_ident(&s2, var) else {
            continue;
        };
        // A body the head may skip or repeat is no place for it (`for (..) a = (b = c) * 5;` leaves `b` unset with no pass),
        // nor is the head of a loop: only the condition of an `if` or a `switch` is read once.
        let word: String = s2.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        match word.as_str() {
            "for" | "while" | "do" | "else" => continue,
            "if" | "switch" => {
                let mut depth = 0i32;
                let closed = s2.char_indices().find(|&(_, c)| {
                    depth += (c == '(') as i32 - (c == ')') as i32;
                    c == ')' && depth == 0
                });
                if closed.map_or(true, |(at, _)| at < b_start) {
                    continue;
                }
            }
            _ => {}
        }
        // Avoid replacing LHS of assignment
        let before_in_s2 = s2[..b_start].trim();
        if before_in_s2.is_empty() {
            continue;
        }
        let mut new_s2 = String::with_capacity(s2.len() + rhs.len() + 6);
        new_s2.push_str(&s2[..b_start]);
        new_s2.push('(');
        new_s2.push_str(var);
        new_s2.push_str(" = ");
        new_s2.push_str(rhs);
        new_s2.push(')');
        new_s2.push_str(&s2[b_end..]);
        push_unique(
            out,
            seen,
            "embedded_assign_first_use",
            replace_span(source, st1, en2, &new_s2),
            &mut count,
        );
    }
}

// 5. flag_one_reset_decrement
fn run_flag_one_reset_decrement(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut set_to_one = HashSet::new();
    for &(st, en) in stmts {
        let raw = text(&source[st..en]);
        if let Some((lhs, rhs)) = parse_simple_assign(&raw) {
            if rhs == "1" {
                set_to_one.insert(lhs.to_string());
            }
        }
    }
    if set_to_one.is_empty() {
        return;
    }
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        if let Some((lhs, rhs)) = parse_simple_assign(&raw) {
            if rhs == "0" && set_to_one.contains(lhs) {
                let rep = format!("{lhs} -= 1;");
                push_unique(
                    out,
                    seen,
                    "flag_one_reset_decrement",
                    replace_span(source, st, en, &rep),
                    &mut count,
                );
            }
        }
    }
}

// 6. binary_add_operands_stage_swap
fn run_binary_add_operands_stage_swap(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((lhs, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        let Some((a, b)) = split_top_level_binop(rhs, '+') else {
            continue;
        };
        // Only fire when both operands are non-trivial (not plain idents/literals)
        let trivial = |e: &str| is_ident(e) || parse_int_literal(e).is_some();
        if trivial(a) || trivial(b) {
            continue;
        }
        let rep = format!("{{ s32 __add_a = {a}; s32 __add_b = {b}; {lhs} = __add_b + __add_a; }}");
        push_unique(
            out,
            seen,
            "binary_add_operands_stage_swap",
            replace_span(source, st, en, &rep),
            &mut count,
        );
    }
}

fn split_top_level_args(args: &str) -> Vec<(usize, usize)> {
    let chars: Vec<char> = args.chars().collect();
    let mut out = Vec::new();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut start = 0usize;
    let mut byte_idx = 0usize;
    for c in chars {
        match c {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            ',' if paren == 0 && bracket == 0 => {
                out.push((start, byte_idx));
                start = byte_idx + 1;
            }
            _ => {}
        }
        byte_idx += c.len_utf8();
    }
    if start <= args.len() {
        out.push((start, args.len()));
    }
    out
}

// 7. argument_comma_multi_store
fn run_argument_comma_multi_store(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for w in stmts.windows(3) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        let (st3, en3) = w[2];
        if !source[en1..st2].iter().all(|c| c.is_whitespace())
            || !source[en2..st3].iter().all(|c| c.is_whitespace())
        {
            continue;
        }
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let s3 = text(&source[st3..en3]);
        let Some((v1, e1)) = parse_simple_assign(&s1) else {
            continue;
        };
        let Some((v2, e2)) = parse_simple_assign(&s2) else {
            continue;
        };
        let s3_body = match s3.trim().strip_suffix(';') {
            Some(b) => b.trim(),
            None => continue,
        };
        // Check `callee(arg0, ..., argk)`
        let Some(open_p) = s3_body.find('(') else {
            continue;
        };
        if !s3_body.ends_with(')') || !is_ident(s3_body[..open_p].trim()) {
            continue;
        }
        let inner = &s3_body[open_p + 1..s3_body.len() - 1];
        let args = split_top_level_args(inner);
        if args.len() < 2 {
            continue;
        }
        for (idx, &(a_st, a_en)) in args.iter().enumerate().skip(1) {
            let arg_text = inner[a_st..a_en].trim();
            if !contains_ident(arg_text, v2) && !contains_ident(arg_text, v1) {
                continue;
            }
            // Ensure earlier args don't reference v1 or v2
            let earlier_uses = args[..idx].iter().any(|&(ps, pe)| {
                let t = &inner[ps..pe];
                contains_ident(t, v1) || contains_ident(t, v2)
            });
            if earlier_uses {
                continue;
            }
            let leading_ws = &inner[a_st..a_en][..inner[a_st..a_en].len() - inner[a_st..a_en].trim_start().len()];
            let mut new_inner = String::new();
            new_inner.push_str(&inner[..a_st]);
            new_inner.push_str(leading_ws);
            new_inner.push_str(&format!("({v1} = {e1}, {v2} = {e2}, {arg_text})"));
            new_inner.push_str(&inner[a_en..]);
            let rep = format!("{}({});", &s3_body[..open_p], new_inner);
            push_unique(
                out,
                seen,
                "argument_comma_multi_store",
                replace_span(source, st1, en3, &rep),
                &mut count,
            );
            break;
        }
    }
}

fn replace_all_ident(haystack: &str, ident: &str, replacement: &str) -> String {
    let chars: Vec<char> = haystack.chars().collect();
    let needle: Vec<char> = ident.chars().collect();
    if needle.is_empty() || needle.len() > chars.len() {
        return haystack.to_string();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut i = 0;
    while i < chars.len() {
        if i + needle.len() <= chars.len() && chars[i..i + needle.len()] == needle[..] {
            let left_ok = i == 0 || !word(chars[i - 1]);
            let right_ok = i + needle.len() == chars.len() || !word(chars[i + needle.len()]);
            if left_ok && right_ok {
                out.push_str(replacement);
                i += needle.len();
                continue;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

// 8. add_self_stage_expr: `a = b + a;` -> `a = ({ s32 __add_tmp = b; __add_tmp += a; __add_tmp; });`
fn run_add_self_stage_expr(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((lhs, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        let Some((a, b)) = split_top_level_binop(rhs, '+') else {
            continue;
        };
        let other = if b == lhs && is_ident(a) && a != lhs {
            a
        } else if a == lhs && is_ident(b) && b != lhs {
            b
        } else {
            continue;
        };
        let rep_a = format!("{lhs} = ({{ s32 __add_tmp = {other}; __add_tmp += {lhs}; __add_tmp; }});");
        push_unique(
            out,
            seen,
            "add_self_stage_expr",
            replace_span(source, st, en, &rep_a),
            &mut count,
        );
        let rep_b = format!("{{ s32 __add_tmp = {other}; __add_tmp += {lhs}; {lhs} = __add_tmp; }}");
        push_unique(
            out,
            seen,
            "add_self_stage_expr",
            replace_span(source, st, en, &rep_b),
            &mut count,
        );
        let rep_c = format!("{lhs} = {other} - -{lhs};");
        push_unique(
            out,
            seen,
            "add_self_stage_expr",
            replace_span(source, st, en, &rep_c),
            &mut count,
        );
    }
}

// 9. Commute explicitly cast byte-pointer additions. The historic family
// name remains stable, but integer casts would discard the operand's scale.
fn run_pointer_sum_u32_swap(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((lhs, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        let Some((pointer, offset)) = split_top_level_binop(rhs, '+') else {
            continue;
        };
        let Some(base) = pointer.strip_prefix("(s8 *)").or_else(|| pointer.strip_prefix("(u8 *)")) else {
            continue;
        };
        if !is_ident(base.trim()) || is_ident(offset) || parse_int_literal(offset).is_some() {
            continue;
        }
        let replacement = format!("{lhs} = ({offset}) + {pointer};");
        push_unique(
            out,
            seen,
            "pointer_sum_u32_swap",
            replace_span(source, st, en, &replacement),
            &mut count,
        );
    }
}

// 10. inline_two_use_ptr_temp: `tmp = base + offset; <stmt using tmp twice>` -> inline `tmp` when dead afterwards
fn run_inline_two_use_ptr_temp(
    source: &[char],
    body_end: usize,
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for w in stmts.windows(2) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        if !source[en1..st2].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let Some((var, rhs)) = parse_simple_assign(&s1) else {
            continue;
        };
        if !rhs.contains('+') || contains_ident(rhs, var) {
            continue;
        }
        if count_ident(&s2, var) != 2 {
            continue;
        }
        let after = text(&source[en2..body_end]);
        if contains_ident(&after, var) {
            continue;
        }
        let inlined = replace_all_ident(&s2, var, &format!("({rhs})"));
        push_unique(
            out,
            seen,
            "inline_two_use_ptr_temp",
            replace_span(source, st1, en2, &inlined),
            &mut count,
        );
    }
}

// 11. adjacent_local_assign_swap: `a = e1; b = e2; goto L;` -> `b = e2; a = e1; goto L;`
fn run_adjacent_local_assign_swap(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for w in stmts.windows(3) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        let (st3, en3) = w[2];
        if !source[en1..st2].iter().all(|c| c.is_whitespace())
            || !source[en2..st3].iter().all(|c| c.is_whitespace())
        {
            continue;
        }
        let s3 = text(&source[st3..en3]);
        if !s3.trim_start().starts_with("goto ") {
            continue;
        }
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let Some((v1, e1)) = parse_simple_assign(&s1) else {
            continue;
        };
        let Some((v2, e2)) = parse_simple_assign(&s2) else {
            continue;
        };
        if v1 == v2 || contains_ident(e1, v2) || contains_ident(e2, v1) {
            continue;
        }
        let sep = text(&source[en1..st2]);
        let rep = format!("{s2}{sep}{s1}");
        push_unique(
            out,
            seen,
            "adjacent_local_assign_swap",
            replace_span(source, st1, en2, &rep),
            &mut count,
        );
    }
}

// 12. u16_local_widen_u32: `u16 var;` -> `u32 var;`
fn run_u16_local_widen_u32(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let trimmed = raw.trim();
        if let Some(rest) = trimmed.strip_prefix("u16 ") {
            if let Some(name) = rest.strip_suffix(';') {
                let name = name.trim();
                if is_ident(name) {
                    let rep = format!("u32 {name};");
                    push_unique(
                        out,
                        seen,
                        "u16_local_widen_u32",
                        replace_span(source, st, en, &rep),
                        &mut count,
                    );
                }
            }
        }
    }
}

// 13. loop_shared_diff_scratch: `acc += a - b;` -> `{ s32 __diff_tmp = a - b; acc += __diff_tmp; }`
//     and `x = a - b; acc += x;` -> `{ s32 __diff_tmp = a - b; acc += __diff_tmp; }`
fn run_loop_shared_diff_scratch(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some(body) = raw.trim().strip_suffix(';') else {
            continue;
        };
        if let Some(pos) = body.find("+=") {
            let acc = body[..pos].trim();
            let rhs = body[pos + 2..].trim();
            if is_ident(acc) && split_top_level_binop(rhs, '-').is_some() {
                let rep = format!("{{ s32 __diff_tmp = {rhs}; {acc} += __diff_tmp; }}");
                push_unique(
                    out,
                    seen,
                    "loop_shared_diff_scratch",
                    replace_span(source, st, en, &rep),
                    &mut count,
                );
            }
        }
    }
}

// 14. guarded_clamp_ternary_store: `var = a; if (cond) { var = b; } dst = var;` -> `dst = (cond) ? (b) : (a);`
fn run_guarded_clamp_ternary_store(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let body_str = text(&source[body_start..body_end]);
    let stmts = simple_statements(clean, body_start, body_end, false);
    for w in stmts.windows(3) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        let (st3, en3) = w[2];
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let s3 = text(&source[st3..en3]);
        let Some((var, init_val)) = parse_simple_assign(&s1) else {
            continue;
        };
        let Some((var2, clamped_val)) = parse_simple_assign(&s2) else {
            continue;
        };
        if var != var2 {
            continue;
        }
        // Check that between en1 and st2 there is `if (<cond>) {`
        let between = text(&source[en1..st2]);
        let between_trim = between.trim();
        let Some(after_if) = between_trim.strip_prefix("if") else {
            continue;
        };
        let after_if_chars: Vec<char> = after_if.trim_start().chars().collect();
        if after_if_chars.first() != Some(&'(') {
            continue;
        }
        let Some(close_p) = match_delim(&after_if_chars, 0) else {
            continue;
        };
        let cond = text(&after_if_chars[1..close_p]);
        // Check that s3 is `<dst> = var;`
        let Some(s3_body) = s3.trim().strip_suffix(';') else {
            continue;
        };
        let Some(eq_pos) = s3_body.rfind('=') else {
            continue;
        };
        if s3_body[eq_pos + 1..].trim() != var {
            continue;
        }
        let dst = s3_body[..eq_pos].trim();
        if dst.is_empty() || dst.ends_with(['=', '!', '<', '>']) {
            continue;
        }
        // Make sure `var` is not used outside this 3-statement cluster
        if count_ident(&body_str, var) > 4 {
            continue;
        }
        let rep = format!("{dst} = ({cond}) ? ({clamped_val}) : ({init_val});");
        push_unique(
            out,
            seen,
            "guarded_clamp_ternary_store",
            replace_span(source, st1, en3, &rep),
            &mut count,
        );
    }
}

// 15. f32_mul_before_f64_stage: `(f64)(expr * k)` -> `{ f32 __f32_tmp = expr; __f32_tmp *= k; ... (f64)__f32_tmp ... }`
fn run_f32_mul_before_f64_stage(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some(pos) = raw.find("(f64)(") else {
            continue;
        };
        let after = &raw[pos + 5..];
        let after_chars: Vec<char> = after.chars().collect();
        let Some(close_p) = match_delim(&after_chars, 0) else {
            continue;
        };
        let inner = text(&after_chars[1..close_p]);
        let Some((lhs, rhs)) = split_top_level_binop(&inner, '*') else {
            continue;
        };
        if lhs.is_empty() || rhs.is_empty() {
            continue;
        }
        let close_bytes: usize = after_chars[..=close_p].iter().map(|c| c.len_utf8()).sum();
        let mut replaced_stmt = String::with_capacity(raw.len() + 16);
        replaced_stmt.push_str(&raw[..pos + 5]);
        replaced_stmt.push_str("__f32_tmp");
        replaced_stmt.push_str(&after[close_bytes..]);
        let rep = format!("{{ f32 __f32_tmp = {lhs}; __f32_tmp *= {rhs}; {replaced_stmt} }}");
        push_unique(
            out,
            seen,
            "f32_mul_before_f64_stage",
            replace_span(source, st, en, &rep),
            &mut count,
        );
    }
}

// 16. arg_indexed_load_stmt_expr: `*(T *)((u8 *)base + off + (i << k))` or `*(T *)(base + off + stride * i)`
//     inside a call argument -> `({ u8 *__b = base; __b += i << k; *(T *)(__b + off); })`
fn run_arg_indexed_load_stmt_expr(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some(body) = raw.trim().strip_suffix(';') else {
            continue;
        };
        let Some(open_p) = body.find('(') else {
            continue;
        };
        if !body.ends_with(')') || !is_ident(body[..open_p].trim()) {
            continue;
        }
        let inner = &body[open_p + 1..body.len() - 1];
        let args = split_top_level_args(inner);
        for &(a_st, a_en) in &args {
            let arg = inner[a_st..a_en].trim();
            // Match `*(<type> *)(<addr>)`
            let Some(after_star) = arg.strip_prefix("*(") else {
                continue;
            };
            let Some(ptr_end) = after_star.find("*)(") else {
                continue;
            };
            let ty = after_star[..ptr_end].trim();
            let addr_part = &after_star[ptr_end + 2..];
            if !addr_part.starts_with('(') || !addr_part.ends_with(')') {
                continue;
            }
            let addr = &addr_part[1..addr_part.len() - 1];
            let Some((left, right)) = split_top_level_binop(addr, '+') else {
                continue;
            };
            // Support both `base + off + stride` (splits as `base` and `off + stride`)
            // and `(base + off) + stride`
            let (base_raw, off, index_part) = if let Some((o, r)) = split_top_level_binop(right, '+') {
                (left, o, r)
            } else if let Some((b, o)) = split_top_level_binop(left, '+') {
                (b, o, right)
            } else {
                continue;
            };
            let base = strip_cast_prefix(base_raw);
            if !is_ident(base) || parse_int_literal(off).is_none() {
                continue;
            }
            let shift_expr = if let Some((s_lhs, s_rhs)) = split_top_level_binop(index_part, '*') {
                if let Some(v) = parse_int_literal(s_lhs) {
                    if v.is_power_of_two() && v >= 2 && is_ident(s_rhs) {
                        format!("{s_rhs} << {}", v.trailing_zeros())
                    } else {
                        continue;
                    }
                } else if let Some(v) = parse_int_literal(s_rhs) {
                    if v.is_power_of_two() && v >= 2 && is_ident(s_lhs) {
                        format!("{s_lhs} << {}", v.trailing_zeros())
                    } else {
                        continue;
                    }
                } else {
                    continue;
                }
            } else if index_part.contains("<<") {
                index_part.trim_matches(|c| c == '(' || c == ')').to_string()
            } else {
                continue;
            };
            let staged = format!(
                "({{ u8 *__b = {base}; __b += {shift_expr}; *({ty} *)(__b + {off}); }})"
            );
            let leading_ws =
                &inner[a_st..a_en][..inner[a_st..a_en].len() - inner[a_st..a_en].trim_start().len()];
            let mut new_inner = String::new();
            new_inner.push_str(&inner[..a_st]);
            new_inner.push_str(leading_ws);
            new_inner.push_str(&staged);
            new_inner.push_str(&inner[a_en..]);
            let rep = format!("{}({});", &body[..open_p], new_inner);
            push_unique(
                out,
                seen,
                "arg_indexed_load_stmt_expr",
                replace_span(source, st, en, &rep),
                &mut count,
            );
            break;
        }
    }
}

// 17. branch_chained_store_sink:
//     `var = A; if (cond) { var = B; } d1 = var; d2 = var; ...`
//     -> `if (cond) { dN = ... = d1 = B; } else { dN = ... = d1 = A; }`
fn run_branch_chained_store_sink(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let mut idx = 0;
    while idx + 3 < stmts.len() && count < PER_FAMILY_LIMIT {
        let (st1, en1) = stmts[idx];
        let (st2, en2) = stmts[idx + 1];
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let (Some((var, val_a)), Some((var2, val_b))) =
            (parse_simple_assign(&s1), parse_simple_assign(&s2))
        else {
            idx += 1;
            continue;
        };
        if var != var2 {
            idx += 1;
            continue;
        }
        let between = text(&source[en1..st2]);
        let Some(after_if) = between.trim().strip_prefix("if") else {
            idx += 1;
            continue;
        };
        let after_if_chars: Vec<char> = after_if.trim_start().chars().collect();
        if after_if_chars.first() != Some(&'(') {
            idx += 1;
            continue;
        }
        let Some(close_p) = match_delim(&after_if_chars, 0) else {
            idx += 1;
            continue;
        };
        let cond = text(&after_if_chars[1..close_p]);
        // Collect consecutive `<dst> = var;` statements starting at idx + 2
        let mut dsts = Vec::new();
        let mut end_pos = en2;
        let mut k = idx + 2;
        while k < stmts.len() {
            let (sk, ek) = stmts[k];
            let sk_str = text(&source[sk..ek]);
            let Some(body) = sk_str.trim().strip_suffix(';') else {
                break;
            };
            let Some(eq_pos) = body.rfind('=') else {
                break;
            };
            if body[eq_pos + 1..].trim() != var {
                break;
            }
            let dst = body[..eq_pos].trim();
            if dst.is_empty() || dst.ends_with(['=', '!', '<', '>']) {
                break;
            }
            dsts.push(dst.to_string());
            end_pos = ek;
            k += 1;
        }
        if dsts.len() >= 2 {
            let indent = line_indent(source, st1);
            let mut chain_b = String::new();
            let mut chain_a = String::new();
            for d in dsts.iter().rev() {
                chain_b.push_str(d);
                chain_b.push_str(" = ");
                chain_a.push_str(d);
                chain_a.push_str(" = ");
            }
            chain_b.push_str(val_b);
            chain_a.push_str(val_a);
            let rep = format!(
                "if ({cond}) {{\n{indent}    {chain_b};\n{indent}}} else {{\n{indent}    {chain_a};\n{indent}}}"
            );
            push_unique(
                out,
                seen,
                "branch_chained_store_sink",
                replace_span(source, st1, end_pos, &rep),
                &mut count,
            );
        }
        idx += 1;
    }
}

// 18. signed_bias_shift_to_div:
//     `if (v < 0) v += (2^k - 1); <stmt using (v >> k)>` -> `<stmt using v / 2^k>`
fn run_signed_bias_shift_to_div(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for w in stmts.windows(2) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let (st1, en1) = w[0];
        let (st2, en2) = w[1];
        if !source[en1..st2].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let s1 = text(&source[st1..en1]);
        let s2 = text(&source[st2..en2]);
        let Some(after_if) = s1.trim().strip_prefix("if") else {
            continue;
        };
        let chars: Vec<char> = after_if.trim_start().chars().collect();
        if chars.first() != Some(&'(') {
            continue;
        }
        let Some(close_p) = match_delim(&chars, 0) else {
            continue;
        };
        let cond = text(&chars[1..close_p]);
        let Some(var) = cond.trim().strip_suffix("< 0").map(|x| x.trim()) else {
            continue;
        };
        if !is_ident(var) {
            continue;
        }
        let rest = text(&chars[close_p + 1..]);
        let rest = rest.trim().strip_suffix(';').unwrap_or(rest.trim()).trim();
        let Some(after_var) = rest.strip_prefix(var) else {
            continue;
        };
        let Some(bias_str) = after_var.trim().strip_prefix("+=").map(|x| x.trim()) else {
            continue;
        };
        let Some(bias) = parse_int_literal(bias_str) else {
            continue;
        };
        let pow2 = bias.wrapping_add(1);
        if pow2 < 2 || !pow2.is_power_of_two() {
            continue;
        }
        let shift = pow2.trailing_zeros();
        let pat_paren = format!("({var} >> {shift})");
        let div_str = if bias_str.starts_with("0x") || bias_str.starts_with("0X") {
            format!("{var} / 0x{pow2:X}")
        } else {
            format!("{var} / {pow2}")
        };
        if s2.contains(&pat_paren) {
            let mut new_s2 = s2.replacen(&pat_paren, &div_str, 1);
            // Also try swapping `div_str + rhs` -> `rhs + div_str` on RHS of `=`
            push_unique(
                out,
                seen,
                "signed_bias_shift_to_div",
                replace_span(source, st1, en2, &new_s2),
                &mut count,
            );
            if let Some(eq_pos) = new_s2.find('=') {
                let rhs = new_s2[eq_pos + 1..].trim().trim_end_matches(';').trim();
                if let Some((a, b)) = split_top_level_binop(rhs, '+') {
                    if a == div_str {
                        new_s2 = format!("{} = {b} + {a};", new_s2[..eq_pos].trim());
                        push_unique(
                            out,
                            seen,
                            "signed_bias_shift_to_div",
                            replace_span(source, st1, en2, &new_s2),
                            &mut count,
                        );
                    }
                }
            }
        }
    }
}

// 19. bitwise_or_zero_stage_swap:
//     `if ((lhs | rhs) == 0) { ... }` -> `{ u16 __or_x = lhs; u16 __or_y = rhs; if ((__or_y | __or_x) == 0) { ... } }`
fn run_bitwise_or_zero_stage_swap(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let mut i = body_start;
    while i + 3 < body_end && count < PER_FAMILY_LIMIT {
        if clean[i] == 'i'
            && clean[i + 1] == 'f'
            && (i == body_start || !word(clean[i - 1]))
            && !word(clean[i + 2])
        {
            let p = skip_ws(clean, i + 2);
            if p < body_end && clean[p] == '(' {
                if let Some(close_p) = match_delim(clean, p) {
                    let cond = text(&source[p + 1..close_p]);
                    if let Some(lhs_eq) = cond.trim().strip_suffix("== 0").map(|x| x.trim()) {
                        let inner = lhs_eq
                            .strip_prefix('(')
                            .and_then(|x| x.strip_suffix(')'))
                            .unwrap_or(lhs_eq)
                            .trim();
                        if let Some((a, b)) = split_top_level_binop(inner, '|') {
                            let brace = skip_ws(clean, close_p + 1);
                            if brace < body_end && clean[brace] == '{' {
                                if let Some(close_b) = match_delim(clean, brace) {
                                    let ty = if a.contains("u16 *") && b.contains("u16 *") {
                                        "u16"
                                    } else {
                                        "u32"
                                    };
                                    let body_block = text(&source[brace..=close_b]);
                                    let rep = format!(
                                        "{{ {ty} __or_x = {a}; {ty} __or_y = {b}; if ((__or_y | __or_x) == 0) {body_block} }}"
                                    );
                                    push_unique(
                                        out,
                                        seen,
                                        "bitwise_or_zero_stage_swap",
                                        replace_span(source, i, close_b + 1, &rep),
                                        &mut count,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

// 20. define_addr_to_extern_array:
//     `#define D_XXXXXXXX ((T *)0xXXXXXXXX)` -> `extern T D_XXXXXXXX[];`
fn run_define_addr_to_extern_array(
    source: &[char],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let src_str = text(source);
    let mut char_offset = 0usize;
    for line in src_str.split_inclusive('\n') {
        let line_len = line.chars().count();
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("#define ") {
            let parts: Vec<&str> = rest.splitn(2, char::is_whitespace).collect();
            if parts.len() == 2 {
                let sym = parts[0].trim();
                let val = parts[1].trim();
                if sym.starts_with("D_") && is_ident(sym) {
                    if let Some(inner) = val.strip_prefix("((").and_then(|x| x.strip_suffix(')')) {
                        if let Some(ptr_pos) = inner.find("*)0x") {
                            let ty = inner[..ptr_pos].trim();
                            if !ty.is_empty() && ty.chars().all(|c| word(c) || c == ' ') {
                                let nl = if line.ends_with('\n') { "\n" } else { "" };
                                let rep = format!("extern {ty} {sym}[];{nl}");
                                push_unique(
                                    out,
                                    seen,
                                    "define_addr_to_extern_array",
                                    replace_span(source, char_offset, char_offset + line_len, &rep),
                                    &mut count,
                                );
                            }
                        }
                    }
                }
            }
        }
        char_offset += line_len;
    }
}

// 21. nested_if_and_chain: `if (A && B && C) { ... }` -> `if (A) { if (B) { if (C) { ... } } }`
fn split_top_level_and_chain(expr: &str) -> Vec<&str> {
    let chars: Vec<char> = expr.chars().collect();
    let mut parts = Vec::new();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut start = 0usize;
    let mut byte_idx = 0usize;
    let mut i = 0usize;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '(' => paren += 1,
            ')' => paren = paren.saturating_sub(1),
            '[' => bracket += 1,
            ']' => bracket = bracket.saturating_sub(1),
            '&' if paren == 0 && bracket == 0 && i + 1 < chars.len() && chars[i + 1] == '&' => {
                parts.push(expr[start..byte_idx].trim());
                byte_idx += 2;
                i += 2;
                start = byte_idx;
                continue;
            }
            _ => {}
        }
        byte_idx += c.len_utf8();
        i += 1;
    }
    if start <= expr.len() {
        parts.push(expr[start..].trim());
    }
    parts
}

fn run_nested_if_and_chain(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let mut i = body_start;
    while i + 3 < body_end && count < PER_FAMILY_LIMIT {
        if clean[i] == 'i'
            && clean[i + 1] == 'f'
            && (i == body_start || !word(clean[i - 1]))
            && !word(clean[i + 2])
        {
            let p = skip_ws(clean, i + 2);
            if p < body_end && clean[p] == '(' {
                if let Some(close_p) = match_delim(clean, p) {
                    let cond = text(&source[p + 1..close_p]);
                    let parts = split_top_level_and_chain(&cond);
                    if parts.len() >= 2 && parts.iter().all(|x| !x.is_empty()) {
                        let brace = skip_ws(clean, close_p + 1);
                        if brace < body_end && clean[brace] == '{' {
                            if let Some(close_b) = match_delim(clean, brace) {
                                // Skip if followed by `else`
                                let after_b = skip_ws(clean, close_b + 1);
                                let has_else = after_b + 4 <= body_end
                                    && text(&clean[after_b..after_b + 4]) == "else"
                                    && (after_b + 4 == body_end || !word(clean[after_b + 4]));
                                if !has_else {
                                    let body_block = text(&source[brace..=close_b]);
                                    let mut nested = String::new();
                                    for (idx, part) in parts.iter().enumerate() {
                                        if idx > 0 {
                                            nested.push(' ');
                                        }
                                        nested.push_str("if (");
                                        nested.push_str(part);
                                        nested.push(')');
                                    }
                                    nested.push(' ');
                                    nested.push_str(&body_block);
                                    push_unique(
                                        out,
                                        seen,
                                        "nested_if_and_chain",
                                        replace_span(source, i, close_b + 1, &nested),
                                        &mut count,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

// 23. param_tail_copy_split: copy `argN` into `s32 __p_tail = argN;` at function entry and use `__p_tail` in a late `if` block
fn run_param_tail_copy_split(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    // Find last `if (...) { ... }` block that references `arg0`..`arg3`
    let mut last_if: Option<(usize, usize)> = None;
    let mut i = body_start;
    while i + 3 < body_end {
        if clean[i] == 'i'
            && clean[i + 1] == 'f'
            && (i == body_start || !word(clean[i - 1]))
            && !word(clean[i + 2])
        {
            let p = skip_ws(clean, i + 2);
            if p < body_end && clean[p] == '(' {
                if let Some(close_p) = match_delim(clean, p) {
                    let brace = skip_ws(clean, close_p + 1);
                    if brace < body_end && clean[brace] == '{' {
                        if let Some(close_b) = match_delim(clean, brace) {
                            last_if = Some((i, close_b + 1));
                        }
                    }
                }
            }
        }
        i += 1;
    }
    let Some((if_st, if_en)) = last_if else {
        return;
    };
    let before_if = text(&source[body_start..if_st]);
    let if_text = text(&source[if_st..if_en]);
    let after_if = text(&source[if_en..body_end]);
    for arg in ["arg0", "arg1", "arg2", "arg3"] {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        if contains_ident(&before_if, arg)
            && contains_ident(&if_text, arg)
            && !contains_ident(&after_if, arg)
        {
            let new_if = replace_all_ident(&if_text, arg, "__p_tail");
            let mut out_src = String::with_capacity(source.len() + 32);
            out_src.push_str(&text(&source[..body_start]));
            out_src.push_str(&format!("\n    s32 __p_tail = {arg};"));
            out_src.push_str(&text(&source[body_start..if_st]));
            out_src.push_str(&new_if);
            out_src.push_str(&text(&source[if_en..]));
            push_unique(
                out,
                seen,
                "param_tail_copy_split",
                out_src.chars().collect(),
                &mut count,
            );
        }
    }
}

// 24. param_copy_local_elim: `local = argN;` -> use `argN` directly in the rest of the body
fn run_param_copy_local_elim(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let body = &clean[body_start..body_end];
    // Replacing every later use requires the copy to execute on the path to
    // each use. A nested copy can reach a join with a different definition.
    // A goto or directive can also let execution skip a top-level copy.
    if body.contains(&'#') || contains_ident(&text(body), "goto") {
        return;
    }
    let mut count = 0;
    for (st, en) in simple_statements(clean, body_start, body_end, true) {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((lhs, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        if !matches!(rhs, "arg0" | "arg1" | "arg2" | "arg3") || lhs == rhs {
            continue;
        }
        let after = text(&source[en..body_end]);
        if !contains_ident(&after, lhs) || contains_ident(&after, rhs) {
            continue;
        }
        let before = text(&source[body_start..st]);
        let new_after = replace_all_ident(&after, lhs, rhs);
        let mut out_src = String::with_capacity(source.len());
        out_src.push_str(&text(&source[..body_start]));
        out_src.push_str(&before);
        out_src.push_str(&new_after);
        out_src.push_str(&text(&source[body_end..]));
        push_unique(
            out,
            seen,
            "param_copy_local_elim",
            out_src.chars().collect(),
            &mut count,
        );
    }
}

// 25. indexed_struct_array_addu_flip:
//     `base[idx * STRIDE + OFF]` -> `((struct { struct { u8 _p0[OFF]; u8 f; u8 _p1[STRIDE - OFF - 1]; } items[1]; } *)base)->items[idx].f`
fn run_indexed_struct_array_addu_flip(
    source: &[char],
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let stmt_chars = &source[st..en];
        for i in 0..stmt_chars.len() {
            if stmt_chars[i] != '[' {
                continue;
            }
            let Some(close) = match_delim(stmt_chars, i) else {
                continue;
            };
            let mut b_start = i;
            while b_start > 0 && word(stmt_chars[b_start - 1]) {
                b_start -= 1;
            }
            let base = text(&stmt_chars[b_start..i]);
            if !is_ident(&base) {
                continue;
            }
            let inside = text(&stmt_chars[i + 1..close]);
            let Some((lhs, rhs)) = split_top_level_binop(&inside, '+') else {
                continue;
            };
            let Some(off) = parse_int_literal(rhs) else {
                continue;
            };
            let Some((idx_expr, stride_str)) = split_top_level_binop(lhs, '*') else {
                continue;
            };
            let Some(stride) = parse_int_literal(stride_str) else {
                continue;
            };
            if !is_ident(idx_expr) || off == 0 || stride <= off + 1 {
                continue;
            }
            let tail = stride - off - 1;
            let member = format!(
                "((struct {{ struct {{ u8 _p0[0x{off:X}]; u8 f; u8 _p1[0x{tail:X}]; }} items[1]; }} *){base})->items[{idx_expr}].f"
            );
            let abs_start = st + b_start;
            let abs_end = st + close + 1;
            push_unique(
                out,
                seen,
                "indexed_struct_array_addu_flip",
                replace_span(source, abs_start, abs_end, &member),
                &mut count,
            );
            break;
        }
    }
}

// 26. const_global_loop_hoist:
//     `extern s32 D_XXXXXXXX;` -> `extern const s32 D_XXXXXXXX;` when `D_XXXXXXXX` is read-only
//     inside the function (lets GCC 2.7.2 `loop.c` hoist its reads/arithmetic via `RTX_UNCHANGING_P`).
fn run_const_global_loop_hoist(
    source: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let body = text(&source[body_start..body_end]);
    let src_str = text(source);
    let mut char_offset = 0usize;
    for line in src_str.split_inclusive('\n') {
        let line_len = line.chars().count();
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("extern s32 ") {
            if let Some(sym) = rest.strip_suffix(';').map(|x| x.trim()) {
                if is_ident(sym)
                    && contains_ident(&body, sym)
                    && !body.contains(&format!("{sym} ="))
                    && !body.contains(&format!("{sym}="))
                    && !body.contains(&format!("&{sym}"))
                {
                    let nl = if line.ends_with('\n') { "\n" } else { "" };
                    let rep = format!("extern const s32 {sym};{nl}");
                    push_unique(
                        out,
                        seen,
                        "const_global_loop_hoist",
                        replace_span(source, char_offset, char_offset + line_len, &rep),
                        &mut count,
                    );
                }
            }
        }
        char_offset += line_len;
    }
}

// 27. branch_local_ptr_split:
//     `else { p = (void *)...; ... p ... }` -> `else { void *__else_p = (void *)...; ... __else_p ... }`
fn run_branch_local_ptr_split(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let mut i = body_start;
    while i + 4 < body_end && count < PER_FAMILY_LIMIT {
        if clean[i] == 'e'
            && clean[i + 1] == 'l'
            && clean[i + 2] == 's'
            && clean[i + 3] == 'e'
            && (i == body_start || !word(clean[i - 1]))
            && !word(clean[i + 4])
        {
            let brace = skip_ws(clean, i + 4);
            if brace < body_end && clean[brace] == '{' {
                if let Some(close_b) = match_delim(clean, brace) {
                    let block_stmts = simple_statements(clean, brace + 1, close_b, false);
                    if let Some(&(first_st, first_en)) = block_stmts.first() {
                        let first_raw = text(&source[first_st..first_en]);
                        if let Some((lhs, rhs)) = parse_simple_assign(&first_raw) {
                            if rhs.starts_with("(void *)") {
                                let after_block = text(&source[close_b + 1..body_end]);
                                let rest_block = text(&source[first_en..close_b]);
                                if contains_ident(&rest_block, lhs)
                                    && !contains_ident(&after_block, lhs)
                                {
                                    let new_rest = replace_all_ident(&rest_block, lhs, "__else_p");
                                    let rep = format!("void *__else_p = {rhs};{new_rest}");
                                    push_unique(
                                        out,
                                        seen,
                                        "branch_local_ptr_split",
                                        replace_span(source, first_st, close_b, &rep),
                                        &mut count,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
}

// 28. addr_low_half_to_cast_and_read:
//     `h = *(u16 *)((u8 *)&w + 2);` -> `h = (u16)w;` paired with redirecting downstream `= w` reads to `(s16)h`.
fn run_addr_low_half_to_cast_and_read(
    source: &[char],
    body_end: usize,
    stmts: &[(usize, usize)],
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    for &(st, en) in stmts {
        if count >= PER_FAMILY_LIMIT {
            break;
        }
        let raw = text(&source[st..en]);
        let Some((h, rhs)) = parse_simple_assign(&raw) else {
            continue;
        };
        let Some(inner) = rhs
            .strip_prefix("*(u16 *)((u8 *)&")
            .and_then(|x| x.strip_suffix(" + 2)"))
        else {
            continue;
        };
        let w = inner.trim();
        if !is_ident(w) {
            continue;
        }
        let after = text(&source[en..body_end]);
        let rep_stmt = format!("{h} = (u16){w};");
        // Paired rewrite: also redirect downstream `= w` to `= (s16)h`
        let redirected = replace_all_ident(&after, w, &format!("(s16){h}"));
        let mut out_src = String::with_capacity(source.len() + 32);
        out_src.push_str(&text(&source[..st]));
        out_src.push_str(&rep_stmt);
        out_src.push_str(&redirected);
        out_src.push_str(&text(&source[body_end..]));
        push_unique(
            out,
            seen,
            "addr_low_half_to_cast_and_read",
            out_src.chars().collect(),
            &mut count,
        );
    }
}

// 29. do_while_limit_to_u8_for:
//     `u32 limit = 0; if (arg != 0 && (limit = arg) != 0) do { ... } while (... < limit);`
//     -> `for (i = 0; i < arg; i++) { ... }`
fn run_do_while_limit_to_u8_for(
    source: &[char],
    clean: &[char],
    body_start: usize,
    body_end: usize,
    out: &mut Vec<(Vec<char>, Vec<char>)>,
    seen: &mut HashSet<String>,
) {
    let mut count = 0;
    let body = text(&source[body_start..body_end]);
    let Some(pos) = body.find("u32 limit = 0;") else {
        return;
    };
    let rest = &body[pos..];
    let Some(do_pos) = rest.find(") do") else {
        return;
    };
    // Extract `arg` from `if (arg != 0 && (limit = arg) != 0) do`
    let header = &rest[..do_pos];
    let Some(if_pos) = header.find("if (") else {
        return;
    };
    let cond = &header[if_pos + 4..];
    let Some(ne_pos) = cond.find(" != 0 && (limit = ") else {
        return;
    };
    let arg = cond[..ne_pos].trim();
    if !is_ident(arg) {
        return;
    }
    // Find `{` after `) do` in `clean`
    let abs_start = body_start + body[..pos].chars().count();
    let do_char_pos = abs_start + rest[..do_pos + 4].chars().count();
    let brace = skip_ws(clean, do_char_pos);
    if brace >= body_end || clean[brace] != '{' {
        return;
    }
    let Some(close_b) = match_delim(clean, brace) else {
        return;
    };
    let after_b = skip_ws(clean, close_b + 1);
    let tail = text(&source[after_b..body_end]);
    if !tail.starts_with("while") {
        return;
    }
    let Some(semi) = tail.find(';') else {
        return;
    };
    let while_end = after_b + tail[..=semi].chars().count();
    let loop_body = text(&source[brace..=close_b]);
    let rep = format!("for (i = 0; i < {arg}; i++) {loop_body}");
    push_unique(
        out,
        seen,
        "do_while_limit_to_u8_for",
        replace_span(source, abs_start, while_end, &rep),
        &mut count,
    );
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    run_define_addr_to_extern_array(source, &mut out, &mut seen);
    let Some(v) = view(source, name) else {
        return out;
    };
    let body_start = v.opening + 1;
    let body_end = v.end.saturating_sub(1);
    let stmts = simple_statements(&v.clean, body_start, body_end, false);

    run_bitwise_and_self_stage(&v.source, &stmts, &mut out, &mut seen);
    run_const_mul_shift_factor(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_indexed_offset_slot_local(&v.source, &stmts, &mut out, &mut seen);
    run_embedded_assign_first_use(&v.source, body_end, &stmts, &mut out, &mut seen);
    run_flag_one_reset_decrement(&v.source, &stmts, &mut out, &mut seen);
    run_binary_add_operands_stage_swap(&v.source, &stmts, &mut out, &mut seen);
    run_argument_comma_multi_store(&v.source, &stmts, &mut out, &mut seen);
    run_add_self_stage_expr(&v.source, &stmts, &mut out, &mut seen);
    run_pointer_sum_u32_swap(&v.source, &stmts, &mut out, &mut seen);
    run_inline_two_use_ptr_temp(&v.source, body_end, &stmts, &mut out, &mut seen);
    run_adjacent_local_assign_swap(&v.source, &stmts, &mut out, &mut seen);
    run_u16_local_widen_u32(&v.source, &stmts, &mut out, &mut seen);
    run_loop_shared_diff_scratch(&v.source, &stmts, &mut out, &mut seen);
    run_guarded_clamp_ternary_store(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_f32_mul_before_f64_stage(&v.source, &stmts, &mut out, &mut seen);
    run_arg_indexed_load_stmt_expr(&v.source, &stmts, &mut out, &mut seen);
    run_branch_chained_store_sink(&v.source, &stmts, &mut out, &mut seen);
    run_signed_bias_shift_to_div(&v.source, &stmts, &mut out, &mut seen);
    run_bitwise_or_zero_stage_swap(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_nested_if_and_chain(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_param_tail_copy_split(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_param_copy_local_elim(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_indexed_struct_array_addu_flip(&v.source, &stmts, &mut out, &mut seen);
    run_const_global_loop_hoist(&v.source, body_start, body_end, &mut out, &mut seen);
    run_branch_local_ptr_split(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_addr_low_half_to_cast_and_read(&v.source, body_end, &stmts, &mut out, &mut seen);
    run_do_while_limit_to_u8_for(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "kmc_expr_shape_repairs.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn by_family(source: &str, family: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"))
            .into_iter()
            .filter(|(f, _)| text(f) == family)
            .map(|(_, t)| text(&t))
            .collect()
    }

    #[test]
    fn bitwise_and_self_stage_matches_button_edge() {
        let src = "void f(s32 cur, s32 prev) {\n    s32 diff = cur ^ prev;\n    cur = diff & cur;\n}\n";
        let out = by_family(src, "bitwise_and_self_stage");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("diff &= cur;\n    cur = diff;"));
        assert!(out[1].contains("{ s32 __and_tmp = diff & cur; cur = __and_tmp; }"));
    }

    #[test]
    fn const_mul_shift_factor_splits_0x510() {
        let src = "u16 f(u8 *base, s32 idx) {\n    return *(u16 *)((0x416 + base) + idx * 0x510);\n}\n";
        let out = by_family(src, "const_mul_shift_factor");
        assert!(out.iter().any(|s| s.contains("((idx * 81) << 4)")));
        assert!(out.iter().any(|s| s.contains("base + ((idx * 81) << 4) + 0x416")));
    }

    #[test]
    fn indexed_offset_slot_local_stages_slot() {
        let src = "u8 *f(u8 *base, s32 i) {\n    u8 *row = base + base[i * 16 + 0x298a] * 0x510;\n    return row;\n}\n";
        let out = by_family(src, "indexed_offset_slot_local");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("u8 *__slot = base + i * 16;\n    u8 *row = base + __slot[0x298a] * 0x510;"));
    }

    #[test]
    fn embedded_assign_first_use_inlines_when_reused() {
        let src = "void f(s32 *a, s32 g) {\n    s32 adj;\n    adj = g;\n    a[0] = a[0] + adj;\n    a[2] = a[2] + adj;\n}\n";
        let out = by_family(src, "embedded_assign_first_use");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("a[0] = a[0] + (adj = g);"));
        assert!(out[0].contains("a[2] = a[2] + adj;"));
    }

    #[test]
    fn flag_one_reset_decrement_rewrites_zero_reset() {
        let src = "s32 f(s32 c) {\n    s32 s0;\n    s0 = 1;\n    if (c) {\n        s0 = 0;\n    }\n    return s0;\n}\n";
        let out = by_family(src, "flag_one_reset_decrement");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s0 -= 1;"));
    }

    #[test]
    fn binary_add_operands_stage_swap_stages_both() {
        let src = "s32 f(s32 arg0, u8 *p, s32 off) {\n    s32 s0;\n    s0 = ((arg0 & 1) << 6) + (*(u16 *)(p + off));\n    return s0;\n}\n";
        let out = by_family(src, "binary_add_operands_stage_swap");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{ s32 __add_a = ((arg0 & 1) << 6); s32 __add_b = (*(u16 *)(p + off)); s0 = __add_b + __add_a; }"));
    }

    #[test]
    fn argument_comma_multi_store_sinks_two_assigns() {
        let src = "void f(s32 s, s32 t) {\n    s32 a1, a2;\n    a2 = t + 0x10;\n    a1 = (a2 * 4) & 0xFFF;\n    EMIT(s, a1 | 0x07000000);\n}\n";
        let out = by_family(src, "argument_comma_multi_store");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("EMIT(s, (a2 = t + 0x10, a1 = (a2 * 4) & 0xFFF, a1 | 0x07000000));"));
    }

    #[test]
    fn add_self_stage_expr_stages_self_add() {
        let src = "void f(s32 temp_a0, s32 temp_s0_3) {\n    temp_a0 = temp_s0_3 + temp_a0;\n}\n";
        let out = by_family(src, "add_self_stage_expr");
        assert_eq!(out.len(), 3);
        assert!(out[0].contains("temp_a0 = ({ s32 __add_tmp = temp_s0_3; __add_tmp += temp_a0; __add_tmp; });"));
        assert!(out[2].contains("temp_a0 = temp_s0_3 - -temp_a0;"));
    }

    #[test]
    fn pointer_sum_preserves_explicit_byte_pointer_arithmetic() {
        let src = "void *f(u32 *base, s32 i) {\n    void *p;\n    p = (u8 *)base + (i * 0x10);\n    return p;\n}\n";
        let out = by_family(src, "pointer_sum_u32_swap");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("p = ((i * 0x10)) + (u8 *)base;"));
    }

    #[test]
    fn pointer_sum_does_not_erase_the_scale_of_an_integer_array() {
        let src = "extern s32 entries[];\nextern struct { s32 value; } index;\ns32 *f(void) {\n    s32 *p;\n    p = entries + index.value;\n    return p;\n}\n";
        assert!(by_family(src, "pointer_sum_u32_swap").is_empty());
    }

    #[test]
    fn inline_two_use_ptr_temp_inlines_both_uses() {
        let src = "s32 f(u8 *g, s32 s2) {\n    u8 *t;\n    t = g + (s2 << 6);\n    return *(u16 *)(t + 0x3AA) + *(u16 *)(t + 0x3AE);\n}\n";
        let out = by_family(src, "inline_two_use_ptr_temp");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("*(u16 *)((g + (s2 << 6)) + 0x3AA) + *(u16 *)((g + (s2 << 6)) + 0x3AE)"));
    }

    #[test]
    fn adjacent_local_assign_swap_before_goto() {
        let src = "void f(u8 *g) {\n    u8 *p;\n    u8 n;\n    p = g; n = 1; goto save7;\nsave7:\n    return;\n}\n";
        let out = by_family(src, "adjacent_local_assign_swap");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("n = 1; p = g; goto save7;"));
    }

    #[test]
    fn u16_local_widen_u32_widens_decl() {
        let src = "s32 f(s32 x) {\n    u16 v;\n    v = x;\n    return v;\n}\n";
        let out = by_family(src, "u16_local_widen_u32");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("u32 v;"));
    }

    #[test]
    fn loop_shared_diff_scratch_stages_diff_add() {
        let src = "s32 f(s32 *p) {\n    s32 s0 = 0;\n    s0 += p[2] - p[1];\n    return s0;\n}\n";
        let out = by_family(src, "loop_shared_diff_scratch");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{ s32 __diff_tmp = p[2] - p[1]; s0 += __diff_tmp; }"));
    }

    #[test]
    fn guarded_clamp_ternary_store_folds_clamp() {
        let src = "void f(u8 *p, s32 x, s32 lo) {\n    s32 v;\n    v = x;\n    if (x < lo) {\n        v = lo;\n    }\n    p[0x6E] = v;\n}\n";
        let out = by_family(src, "guarded_clamp_ternary_store");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("p[0x6E] = (x < lo) ? (lo) : (x);"));
    }

    #[test]
    fn f32_mul_before_f64_stage_splits_product() {
        let src = "void f(s32 *rot, f32 rx, f32 k, f64 d) {\n    rot[0] = (s32)((f64)(rx * k) / d);\n}\n";
        let out = by_family(src, "f32_mul_before_f64_stage");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{ f32 __f32_tmp = rx; __f32_tmp *= k; rot[0] = (s32)((f64)__f32_tmp / d); }"));
    }

    #[test]
    fn arg_indexed_load_stmt_expr_stages_arg_load() {
        let src = "void f(u8 *g, s32 i, void *p) {\n    foo(*(s32 *)((u8 *)g + 0x510 + 8 * i), p);\n}\n";
        let out = by_family(src, "arg_indexed_load_stmt_expr");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("foo(({ u8 *__b = g; __b += i << 3; *(s32 *)(__b + 0x510); }), p);"));
    }

    #[test]
    fn branch_chained_store_sink_sinks_into_else() {
        let src = "void f(s32 *sp, s32 m) {\n    s32 v;\n    v = 0x1333;\n    if (m == 2) {\n        v = 0xC00;\n    }\n    sp[1] = v;\n    sp[2] = v;\n    sp[3] = v;\n}\n";
        let out = by_family(src, "branch_chained_store_sink");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("sp[3] = sp[2] = sp[1] = 0xC00;"));
        assert!(out[0].contains("sp[3] = sp[2] = sp[1] = 0x1333;"));
    }

    #[test]
    fn signed_bias_shift_to_div_folds_div() {
        let src = "void f(s32 *p, s32 *q, s32 v) {\n    if (v < 0) v += 0xFFF;\n    *p = (v >> 12) + *q;\n}\n";
        let out = by_family(src, "signed_bias_shift_to_div");
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("*p = v / 0x1000 + *q;"));
        assert!(out[1].contains("*p = *q + v / 0x1000;"));
    }

    #[test]
    fn bitwise_or_zero_stage_swap_stages_u16_loads() {
        let src = "void f(u8 *p) {\n    if (((*(u16 *)(p + 0)) | (*(u16 *)(p + 2))) == 0) {\n        p[0] = 0;\n    }\n}\n";
        let out = by_family(src, "bitwise_or_zero_stage_swap");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("{ u16 __or_x = (*(u16 *)(p + 0)); u16 __or_y = (*(u16 *)(p + 2)); if ((__or_y | __or_x) == 0) {"));
    }

    #[test]
    fn define_addr_to_extern_array_converts_macro() {
        let src = "#define D_802288C0 ((u8 *)0x802288C0)\nvoid f(void) { D_802288C0[0] = 1; }\n";
        let out = by_family(src, "define_addr_to_extern_array");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern u8 D_802288C0[];\n"));
    }

    #[test]
    fn nested_if_and_chain_splits_three_way_and() {
        let src = "void f(s32 a, s32 b) {\n    if (a == 0 && b != 2 && b >= 3) {\n        g();\n    }\n}\n";
        let out = by_family(src, "nested_if_and_chain");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("if (a == 0) if (b != 2) if (b >= 3) {"));
    }

    #[test]
    fn keeps_nonvoid_return_values_and_their_side_effects() {
        let input = [
            "s32 f(s32 v) {\n    return v;\n}\n",
            "s32 f(u8 *dst) {\n    return (*dst = 0xFF) - 0x100;\n}\n",
        ];
        for src in input {
            let proposals = variants(&cs(src), &cs("f"));
            assert!(proposals.iter().all(|(_, child)| !text(child).contains("return;")));
        }
    }

    #[test]
    fn param_tail_copy_split_copies_arg1_for_tail_if() {
        let src = "void f(s32 arg0, s32 arg1) {\n    g(arg1);\n    if (arg1 < 0) {\n        h(arg1);\n    }\n}\n";
        let out = by_family(src, "param_tail_copy_split");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s32 __p_tail = arg1;"));
        assert!(out[0].contains("if (__p_tail < 0)"));
    }

    #[test]
    fn param_copy_local_elim_uses_arg0_directly() {
        let src = "void f(char *arg0) {\n    char *s1;\n    s1 = arg0;\n    g(*s1);\n}\n";
        let out = by_family(src, "param_copy_local_elim");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("g(*arg0);"));
        assert!(!out[0].contains("s1 = arg0;"));
    }

    #[test]
    fn param_copy_local_elim_rejects_branch_copy_with_competing_definition() {
        let src = "void f(int arg0) { int count; if (arg0 > 4) { count = 4; } else { count = arg0; } while (count-- > 0) { g(); } }";
        assert!(by_family(src, "param_copy_local_elim").is_empty());
    }

    #[test]
    fn param_copy_local_elim_rejects_goto_past_copy() {
        let src = "void f(int arg0, int flag) { int count = 4; if (flag) goto join; count = arg0; join: while (count-- > 0) { g(); } }";
        assert!(by_family(src, "param_copy_local_elim").is_empty());
    }

    #[test]
    fn indexed_struct_array_addu_flip_rewrites_stride_offset() {
        let src = "u8 f(u8 *saved, s32 j) {\n    return saved[j * 0x510 + 0xB3];\n}\n";
        let out = by_family(src, "indexed_struct_array_addu_flip");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("->items[j].f"));
    }

    #[test]
    fn const_global_loop_hoist_marks_readonly_extern_const() {
        let src = "extern s32 D_800B3BF0;\ns32 f(s32 n) {\n    return D_800B3BF0 / 2 + n;\n}\n";
        let out = by_family(src, "const_global_loop_hoist");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("extern const s32 D_800B3BF0;\n"));
    }

    #[test]
    fn branch_local_ptr_split_splits_else_void_ptr() {
        let src = "void f(s32 c, s32 x, s32 *out) {\n    void *p;\n    if (c) {\n        p = (void *)x;\n        *out = *(s32 *)p;\n    } else {\n        p = (void *)x;\n        *out = *(s32 *)p;\n    }\n}\n";
        let out = by_family(src, "branch_local_ptr_split");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("void *__else_p = (void *)x;"));
        assert!(out[0].contains("*out = *(s32 *)__else_p;"));
    }

    #[test]
    fn addr_low_half_to_cast_and_read_rewrites_pair() {
        let src = "s32 f(s32 x) {\n    s32 sp34 = x + 0x19;\n    u16 sp2E;\n    sp2E = *(u16 *)((u8 *)&sp34 + 2);\n    return sp34 + 0x10;\n}\n";
        let out = by_family(src, "addr_low_half_to_cast_and_read");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("sp2E = (u16)sp34;"));
        assert!(out[0].contains("return (s16)sp2E + 0x10;"));
    }

    #[test]
    fn do_while_limit_to_u8_for_rewrites_loop() {
        let src = "void f(u8 arg1) {\n    u8 i;\n    u32 limit = 0;\n    if (arg1 != 0 && (limit = arg1) != 0) do {\n        g(i);\n    } while (((u32)(i & 0xFF)) < limit);\n}\n";
        let out = by_family(src, "do_while_limit_to_u8_for");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (i = 0; i < arg1; i++) {"));
    }

    #[test]
    fn an_unbraced_body_keeps_its_own_statement() {
        let src = "void f(s32 p, s32 q) {\n    s32 a;\n    s32 b;\n    s32 i;\n    b = q + 1;\n    a = b * 5;\n    g(a, b);\n}\n";
        assert_eq!(by_family(src, "embedded_assign_first_use").len(), 1);
        for head in ["if (p)\n        ", "for (i = 0; i < p; i++)\n        ", "while (p--)\n        "] {
            assert!(by_family(&src.replace("a = b", &format!("{head}a = b")), "embedded_assign_first_use").is_empty(), "{head}");
        }
        assert!(by_family(&src.replace("a = b * 5;", "if (b > 5) a = p;"), "embedded_assign_first_use")[0].contains("if ((b = q + 1) > 5) a = p;"));
    }
}
