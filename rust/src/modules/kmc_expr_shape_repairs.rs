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

/// Split a top-level statement list inside a function body into `(start, end)` char spans
/// (each span covers the statement text up to and including `;`, excluding leading whitespace).
fn simple_statements(clean: &[char], body_start: usize, body_end: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = body_start;
    let mut stmt_start: Option<usize> = None;
    let mut paren = 0usize;
    let mut bracket = 0usize;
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
                stmt_start = None;
            }
        } else if c == ';' && paren == 0 && bracket == 0 {
            if let Some(st) = stmt_start {
                out.push((st, i + 1));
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return Vec::new();
    };
    let body_start = v.opening + 1;
    let body_end = v.end.saturating_sub(1);
    let stmts = simple_statements(&v.clean, body_start, body_end);
    let mut out = Vec::new();
    let mut seen = HashSet::new();

    run_bitwise_and_self_stage(&v.source, &stmts, &mut out, &mut seen);
    run_const_mul_shift_factor(&v.source, &v.clean, body_start, body_end, &mut out, &mut seen);
    run_indexed_offset_slot_local(&v.source, &stmts, &mut out, &mut seen);
    run_embedded_assign_first_use(&v.source, body_end, &stmts, &mut out, &mut seen);
    run_flag_one_reset_decrement(&v.source, &stmts, &mut out, &mut seen);
    run_binary_add_operands_stage_swap(&v.source, &stmts, &mut out, &mut seen);
    run_argument_comma_multi_store(&v.source, &stmts, &mut out, &mut seen);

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
}
