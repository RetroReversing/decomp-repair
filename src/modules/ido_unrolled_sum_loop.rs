//! Rust-only repair: re-roll an IDO `-O2` 4x-unrolled peeled accumulator/sum loop
//! (`if (len > 0) { rem = len & 3; if (rem != 0) { do { ... } while (rem != i); if (i != len) goto loop_4; } else { do { loop_4: ... i += 4; p += 4; } while (i != len); } }`)
//! back into a single simple `for (i = 0; i < len; i++) { sum += *p++; [sum &= MASK;] }` loop.
//!
//! Under IDO `-O2` (`ido-5.3` / `ido-7.1`), a simple counted byte/word sum loop such as
//! libultra's `__osSumcalc`:
//! ```c
//! u16 __osSumcalc(u8 *ptr, s32 length) {
//!     s32 i;
//!     u32 sum;
//!     u8 *tmp;
//!     sum = 0;
//!     tmp = ptr;
//!     for (i = 0; i < length; i++) {
//!         sum += *tmp++;
//!         sum &= 0xFFFF;
//!     }
//!     return sum;
//! }
//! ```
//! is automatically unrolled 4x with a `length & 3` remainder prologue loop. `m2c`
//! decompiles the unrolled assembly into two loops (a 1-element remainder loop and a
//! 4-element `loop_4` body). Re-compiling that unrolled C under IDO `-O2` unrolls the
//! 4-element loop a second time (16x, emitting `subu`/`andi 0xf` and ~90 instructions),
//! stalling near-match search (490 on `__osSumcalc` in `aero-fighters-assaul`).
//! Re-rolling back to the single `for` loop (and narrowing `s32` -> `u16`/`u8` return
//! when a mask is present) recovers the exact source (`490 -> 0` under `ido-5.3 -O2 -mips1`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_unrolled_sum_loop",
    families: &["ido_unrolled_sum_loop"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_unrolled_sum_loop";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn contains_ident(text: &str, name: &str) -> bool {
    let bytes = text.as_bytes();
    let nb = name.as_bytes();
    if nb.is_empty() || bytes.len() < nb.len() {
        return false;
    }
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i + nb.len() <= bytes.len() {
        if &bytes[i..i + nb.len()] == nb {
            let left_ok = i == 0 || !is_id(bytes[i - 1]);
            let right_ok = i + nb.len() == bytes.len() || !is_id(bytes[i + nb.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn find_matching(s: &str, open_idx: usize, open: char, close: char) -> Option<usize> {
    let mut depth = 0i32;
    for (idx, ch) in s[open_idx..].char_indices() {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(open_idx + idx);
            }
        }
    }
    None
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if t.starts_with('(') {
            if let Some(close) = find_matching(t, 0, '(', ')') {
                if close + 1 == t.len() {
                    s = &t[1..close];
                    continue;
                }
            }
        }
        return t;
    }
}

fn parse_int(s: &str) -> Option<i64> {
    let s = strip_outer_parens(s.trim());
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        i64::from_str_radix(hex, 16).ok()
    } else {
        let dec = s.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        dec.parse::<i64>().ok()
    }
}

/// Find top-level binary operator `op` (not inside parens/brackets/braces), returning
/// the byte index of the LAST occurrence (left-associative split).
fn find_top_level_op_last(s: &str, op: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let op_bytes = op.as_bytes();
    if bytes.len() < op_bytes.len() {
        return None;
    }
    let mut depth = 0i32;
    let mut last = None;
    let mut i = 0;
    while i + op_bytes.len() <= bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            _ if depth == 0 && &bytes[i..i + op_bytes.len()] == op_bytes => {
                // Avoid matching `&&` when searching for `&`, or `==`/`!=`/`<=`/`>=` when searching for `=`/`>`.
                let ok = match op {
                    "&" => {
                        let prev = if i > 0 { bytes[i - 1] } else { 0 };
                        let next = bytes.get(i + 1).copied().unwrap_or(0);
                        prev != b'&' && next != b'&' && next != b'='
                    }
                    ">" => {
                        let prev = if i > 0 { bytes[i - 1] } else { 0 };
                        let next = bytes.get(i + 1).copied().unwrap_or(0);
                        prev != b'-' && prev != b'>' && next != b'>' && next != b'='
                    }
                    "=" => {
                        let prev = if i > 0 { bytes[i - 1] } else { 0 };
                        let next = bytes.get(i + 1).copied().unwrap_or(0);
                        !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^')
                            && next != b'='
                    }
                    "+" => {
                        let prev = if i > 0 { bytes[i - 1] } else { 0 };
                        let next = bytes.get(i + 1).copied().unwrap_or(0);
                        prev != b'+' && next != b'+' && next != b'='
                    }
                    _ => true,
                };
                if ok {
                    last = Some(i);
                    i += op_bytes.len();
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    last
}

/// Split a C block into top-level statements (preserving `if (...) { ... } else { ... }`
/// and `do { ... } while (...);` as single items) with their byte spans in `body`.
fn split_top_level_stmts_with_spans(body: &str) -> Vec<(usize, usize)> {
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut out = Vec::new();
    let mut i = 0usize;

    let skip_ws = |mut p: usize| -> usize {
        while p < len && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        p
    };

    while i < len {
        i = skip_ws(i);
        if i >= len {
            break;
        }
        let start = i;

        // Check for `label:`
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let mut j = i;
            while j < len && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'_') {
                j += 1;
            }
            let k = skip_ws(j);
            if k < len && bytes[k] == b':' {
                out.push((start, k + 1));
                i = k + 1;
                continue;
            }
        }

        // Check for `if (...) { ... } [else { ... }]`
        if body[i..].starts_with("if")
            && body[i + 2..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
        {
            let p = skip_ws(i + 2);
            if p < len && bytes[p] == b'(' {
                if let Some(close_p) = find_matching(body, p, '(', ')') {
                    let b = skip_ws(close_p + 1);
                    if b < len && bytes[b] == b'{' {
                        if let Some(close_b) = find_matching(body, b, '{', '}') {
                            let mut end = close_b + 1;
                            let after = skip_ws(end);
                            if body[after..].starts_with("else")
                                && body[after + 4..]
                                    .chars()
                                    .next()
                                    .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
                            {
                                let eb = skip_ws(after + 4);
                                if eb < len && bytes[eb] == b'{' {
                                    if let Some(close_eb) = find_matching(body, eb, '{', '}') {
                                        end = close_eb + 1;
                                    }
                                }
                            }
                            out.push((start, end));
                            i = end;
                            continue;
                        }
                    }
                }
            }
        }

        // Check for `do { ... } while (...);`
        if body[i..].starts_with("do")
            && body[i + 2..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
        {
            let b = skip_ws(i + 2);
            if b < len && bytes[b] == b'{' {
                if let Some(close_b) = find_matching(body, b, '{', '}') {
                    let w = skip_ws(close_b + 1);
                    if body[w..].starts_with("while") {
                        let wp = skip_ws(w + 5);
                        if wp < len && bytes[wp] == b'(' {
                            if let Some(close_wp) = find_matching(body, wp, '(', ')') {
                                let semi = skip_ws(close_wp + 1);
                                if semi < len && bytes[semi] == b';' {
                                    out.push((start, semi + 1));
                                    i = semi + 1;
                                    continue;
                                }
                            }
                        }
                    }
                }
            }
        }

        // Standalone `{ ... }` block
        if bytes[i] == b'{' {
            if let Some(close_b) = find_matching(body, i, '{', '}') {
                out.push((start, close_b + 1));
                i = close_b + 1;
                continue;
            }
        }

        // Regular statement ending in `;`
        let mut paren = 0i32;
        let mut brace = 0i32;
        while i < len {
            match bytes[i] {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' => brace += 1,
                b'}' => {
                    brace -= 1;
                    if brace == 0 && paren == 0 {
                        i += 1;
                        break;
                    }
                }
                b';' if paren == 0 && brace == 0 => {
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        out.push((start, i));
    }
    out
}

#[derive(Clone, Debug)]
struct PeeledSumMatch {
    /// Byte span of the `if (len > 0) { ... }` statement inside `body_str`.
    if_span: (usize, usize),
    /// Optional byte span of a preceding `<idx> = 0;` statement to fold into `for (idx = 0; ...)`.
    idx_init_span: Option<(usize, usize)>,
    len_expr: String,
    rem_var: String,
    idx_var: String,
    ptr_var: String,
    acc_var: String,
    mask: Option<String>,
}

/// Check if an expression is a trivial zero (like `0`, `0U`, `((*p) * 0)`).
fn is_zero_like(expr: &str) -> bool {
    let e = strip_outer_parens(expr);
    if parse_int(e) == Some(0) {
        return true;
    }
    if let Some((_, rhs)) = e.rsplit_once('*') {
        if parse_int(rhs) == Some(0) {
            return true;
        }
    }
    false
}

/// Extract `var` from `var += step;` or `var++;` or `++var;`.
fn parse_step_stmt(stmt: &str) -> Option<(String, i64)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some(lhs) = s.strip_suffix("++") {
        let v = lhs.trim();
        if is_ident(v) {
            return Some((v.to_string(), 1));
        }
    }
    if let Some(rhs) = s.strip_prefix("++") {
        let v = rhs.trim();
        if is_ident(v) {
            return Some((v.to_string(), 1));
        }
    }
    if let Some((lhs, rhs)) = s.split_once("+=") {
        let v = lhs.trim();
        if is_ident(v) {
            if let Some(step) = parse_int(rhs) {
                return Some((v.to_string(), step));
            }
        }
    }
    None
}

/// Extract `(acc_var, ptr_var, optional_mask)` from a single-element accumulation statement like:
/// - `var_v1 = (var_v1 + *var_v0) & 0xFFFF;`
/// - `var_v1 = (((unsigned long long) var_v1) + (*var_v0)) & 0xFFFF;`
/// - `var_v1 += *var_v0;`
fn parse_single_sum_stmt(stmt: &str) -> Option<(String, String, Option<String>)> {
    let s = stmt.trim().strip_suffix(';')?.trim();

    // Form 1: `acc += *ptr` or `acc += *ptr++`
    if let Some((lhs, rhs)) = s.split_once("+=") {
        let acc = lhs.trim();
        if is_ident(acc) {
            if let Some(ptr) = parse_deref_ident(rhs) {
                return Some((acc.to_string(), ptr, None));
            }
        }
        return None;
    }

    // Form 2: `acc = (<acc_term> + *ptr) [& MASK]`
    let eq = find_top_level_op_last(s, "=")?;
    let acc = s[..eq].trim();
    if !is_ident(acc) {
        return None;
    }
    let mut rhs = strip_outer_parens(&s[eq + 1..]);
    let mut mask = None;

    if let Some(amp) = find_top_level_op_last(rhs, "&") {
        let m_str = strip_outer_parens(&rhs[amp + 1..]);
        if let Some(mv) = parse_int(m_str) {
            if mv == 0xFFFF || mv == 0xFF {
                mask = Some(m_str.to_string());
                rhs = strip_outer_parens(&rhs[..amp]);
            }
        }
    }

    let plus = find_top_level_op_last(rhs, "+")?;
    let left = strip_outer_parens(&rhs[..plus]);
    let right = strip_outer_parens(&rhs[plus + 1..]);

    // Check `(acc + *ptr)` or `(*ptr + acc)`
    if let Some(ptr) = parse_deref_ident(right) {
        if expr_is_var_with_optional_cast(left, acc) {
            return Some((acc.to_string(), ptr, mask));
        }
    }
    if let Some(ptr) = parse_deref_ident(left) {
        if expr_is_var_with_optional_cast(right, acc) {
            return Some((acc.to_string(), ptr, mask));
        }
    }
    None
}

fn expr_is_var_with_optional_cast(expr: &str, var: &str) -> bool {
    let e = strip_outer_parens(expr);
    if e == var {
        return true;
    }
    // Tolerate `(unsigned long long) var`, `(u32) var`, etc.
    if e.starts_with('(') {
        if let Some(close) = find_matching(e, 0, '(', ')') {
            let after = strip_outer_parens(&e[close + 1..]);
            if after == var {
                return true;
            }
        }
    }
    false
}

fn parse_deref_ident(expr: &str) -> Option<String> {
    let e = strip_outer_parens(expr);
    let rest = e.strip_prefix('*')?.trim();
    let rest = strip_outer_parens(rest);
    let rest = rest.strip_suffix("++").unwrap_or(rest).trim();
    if is_ident(rest) {
        Some(rest.to_string())
    } else {
        None
    }
}

/// Extract the body of a remainder loop (`do { ... } while (...);` or `label: { ... } if (...) { goto label; }`)
/// and check that its loop condition mentions both `rem_var` and `idx_var`.
fn parse_rem_loop(then_body: &str, rem_var: &str) -> Option<(Vec<String>, String, String, String, Option<String>)> {
    let spans = split_top_level_stmts_with_spans(then_body);
    let stmts: Vec<&str> = spans.iter().map(|&(a, b)| then_body[a..b].trim()).collect();

    // Find the inner statements of the 1-step loop.
    let mut loop_inner: Option<String> = None;
    let mut cond_str: Option<String> = None;

    for (idx, &st) in stmts.iter().enumerate() {
        // Form A: `do { ... } while (cond);`
        if st.starts_with("do")
            && st[2..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
        {
            if let Some(ob) = st.find('{') {
                if let Some(cb) = find_matching(st, ob, '{', '}') {
                    let after = st[cb + 1..].trim();
                    if let Some(w) = after.strip_prefix("while") {
                        let w = w.trim().trim_end_matches(';').trim();
                        loop_inner = Some(st[ob + 1..cb].to_string());
                        cond_str = Some(strip_outer_parens(w).to_string());
                        break;
                    }
                }
            }
        }
        // Form B: `label:` `{ ... }` `if (cond) { goto label; }`
        if st.ends_with(':') && is_ident(st.trim_end_matches(':')) && idx + 2 < stmts.len() {
            let lbl = st.trim_end_matches(':');
            let blk = stmts[idx + 1];
            let if_st = stmts[idx + 2];
            if blk.starts_with('{') && blk.ends_with('}') && if_st.starts_with("if") {
                if let Some(op) = if_st.find('(') {
                    if let Some(cp) = find_matching(if_st, op, '(', ')') {
                        let after = if_st[cp + 1..].trim();
                        if after.contains(&format!("goto {lbl};")) {
                            loop_inner = Some(blk[1..blk.len() - 1].to_string());
                            cond_str = Some(strip_outer_parens(&if_st[op + 1..cp]).to_string());
                            break;
                        }
                    }
                }
            }
        }
    }

    let inner = loop_inner?;
    let cond = cond_str?;
    if !contains_ident(&cond, rem_var) {
        return None;
    }

    let inner_spans = split_top_level_stmts_with_spans(&inner);
    let inner_stmts: Vec<String> = inner_spans
        .iter()
        .map(|&(a, b)| inner[a..b].trim().to_string())
        .collect();
    if inner_stmts.len() < 2 || inner_stmts.len() > 5 {
        return None;
    }

    let mut sum_info: Option<(String, String, Option<String>)> = None;
    let mut steps: Vec<(String, i64)> = Vec::new();
    let mut explicit_mask: Option<(String, String)> = None;

    for st in &inner_stmts {
        if let Some((acc, ptr, m)) = parse_single_sum_stmt(st) {
            sum_info = Some((acc, ptr, m));
            continue;
        }
        if let Some((v, step)) = parse_step_stmt(st) {
            steps.push((v, step));
            continue;
        }
        // Optional `acc &= 0xFFFF;`
        let trimmed = st.trim().trim_end_matches(';').trim();
        if let Some((lhs, rhs)) = trimmed.split_once("&=") {
            let lhs = lhs.trim();
            let rhs = strip_outer_parens(rhs);
            if is_ident(lhs) && matches!(parse_int(rhs), Some(0xFFFF) | Some(0xFF)) {
                explicit_mask = Some((lhs.to_string(), rhs.to_string()));
                continue;
            }
        }
        // Reject unknown statements in the remainder loop.
        return None;
    }

    let (acc_var, ptr_var, mut mask) = sum_info?;
    if mask.is_none() {
        if let Some((mvar, mval)) = explicit_mask {
            if mvar == acc_var {
                mask = Some(mval);
            }
        }
    }

    // Find the counter step (`idx += 1`) where `idx != ptr_var` and `cond` mentions `idx`.
    let mut idx_var: Option<String> = None;
    let mut ptr_step_ok = false;
    for (v, step) in &steps {
        if *v == ptr_var && *step == 1 {
            ptr_step_ok = true;
        } else if *step == 1 && contains_ident(&cond, v) {
            idx_var = Some(v.clone());
        }
    }
    let idx_var = idx_var?;
    // Allow `*ptr++` inside sum statement if no separate `ptr += 1;`
    if !ptr_step_ok && !inner.contains(&format!("{ptr_var}++")) {
        return None;
    }

    Some((inner_stmts, idx_var, ptr_var, acc_var, mask))
}

/// Verify the `else` branch contains a 4x-unrolled `do { [label:] ... } while (idx != len);`
/// stepping `idx += 4` and `ptr += 4` and accumulating into `acc_var` from `ptr_var`.
fn verify_unrolled_else_loop(
    else_body: &str,
    idx_var: &str,
    ptr_var: &str,
    acc_var: &str,
    len_expr: &str,
) -> bool {
    let spans = split_top_level_stmts_with_spans(else_body);
    let mut do_stmt: Option<&str> = None;
    for &(a, b) in &spans {
        let st = else_body[a..b].trim();
        if st.starts_with("do")
            && st[2..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
        {
            do_stmt = Some(st);
            break;
        }
    }
    let Some(st) = do_stmt else {
        return false;
    };
    let Some(ob) = st.find('{') else {
        return false;
    };
    let Some(cb) = find_matching(st, ob, '{', '}') else {
        return false;
    };
    let inner = &st[ob + 1..cb];
    let after = st[cb + 1..].trim();
    let Some(w) = after.strip_prefix("while") else {
        return false;
    };
    let cond = strip_outer_parens(w.trim().trim_end_matches(';').trim());
    if !contains_ident(cond, idx_var) || !cond.contains(len_expr) || !cond.contains("!=") {
        return false;
    }

    let inner_spans = split_top_level_stmts_with_spans(inner);
    let mut saw_idx_4 = false;
    let mut saw_ptr_4 = false;
    let mut saw_acc_4 = false;

    for &(a, b) in &inner_spans {
        let ist = inner[a..b].trim();
        if ist.ends_with(':') && is_ident(ist.trim_end_matches(':')) {
            continue;
        }
        if let Some((v, step)) = parse_step_stmt(ist) {
            if v == idx_var && step == 4 {
                saw_idx_4 = true;
                continue;
            }
            if v == ptr_var && step == 4 {
                saw_ptr_4 = true;
                continue;
            }
        }
        // Check that the accumulation assigns to `acc_var`, mentions `acc_var`, and reads `ptr_var` 4 times.
        let no_semi = ist.trim_end_matches(';').trim();
        if let Some(eq) = find_top_level_op_last(no_semi, "=") {
            if no_semi[..eq].trim() == acc_var {
                let rhs = &no_semi[eq + 1..];
                if contains_ident(rhs, acc_var) && count_ident(rhs, ptr_var) >= 4 {
                    saw_acc_4 = true;
                    continue;
                }
            }
        }
        if let Some((lhs, rhs)) = no_semi.split_once("+=") {
            if lhs.trim() == acc_var && count_ident(rhs, ptr_var) >= 4 {
                saw_acc_4 = true;
                continue;
            }
        }
        // Any other statement inside loop_4 rejects the pattern.
        return false;
    }

    saw_idx_4 && saw_ptr_4 && saw_acc_4
}

fn count_ident(text: &str, name: &str) -> usize {
    let bytes = text.as_bytes();
    let nb = name.as_bytes();
    if nb.is_empty() || bytes.len() < nb.len() {
        return 0;
    }
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut count = 0;
    let mut i = 0;
    while i + nb.len() <= bytes.len() {
        if &bytes[i..i + nb.len()] == nb {
            let left_ok = i == 0 || !is_id(bytes[i - 1]);
            let right_ok = i + nb.len() == bytes.len() || !is_id(bytes[i + nb.len()]);
            if left_ok && right_ok {
                count += 1;
                i += nb.len();
                continue;
            }
        }
        i += 1;
    }
    count
}

fn find_peeled_sum_loop(body: &str) -> Option<PeeledSumMatch> {
    let spans = split_top_level_stmts_with_spans(body);
    for (s_idx, &(a, b)) in spans.iter().enumerate() {
        let st = body[a..b].trim();
        if !st.starts_with("if")
            || !st[2..].chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
        {
            continue;
        }
        let Some(op) = st.find('(') else {
            continue;
        };
        let Some(cp) = find_matching(st, op, '(', ')') else {
            continue;
        };
        let cond = strip_outer_parens(&st[op + 1..cp]);
        // Expect `len > 0`
        let Some(gt) = find_top_level_op_last(cond, ">") else {
            continue;
        };
        let len_expr = strip_outer_parens(&cond[..gt]);
        let zero_rhs = strip_outer_parens(&cond[gt + 1..]);
        if !is_ident(len_expr) || parse_int(zero_rhs) != Some(0) {
            continue;
        }

        let after_cond = st[cp + 1..].trim();
        if !after_cond.starts_with('{') || !after_cond.ends_with('}') {
            continue;
        }
        let if_inner = &after_cond[1..after_cond.len() - 1];
        let inner_spans = split_top_level_stmts_with_spans(if_inner);
        if inner_spans.len() != 2 {
            continue;
        }

        // First stmt: `rem = len & 3;`
        let s0 = if_inner[inner_spans[0].0..inner_spans[0].1]
            .trim()
            .trim_end_matches(';')
            .trim();
        let Some(eq) = find_top_level_op_last(s0, "=") else {
            continue;
        };
        let rem_var = s0[..eq].trim();
        if !is_ident(rem_var) {
            continue;
        }
        let rem_rhs = strip_outer_parens(&s0[eq + 1..]);
        let Some(amp) = find_top_level_op_last(rem_rhs, "&") else {
            continue;
        };
        if strip_outer_parens(&rem_rhs[..amp]) != len_expr
            || parse_int(&rem_rhs[amp + 1..]) != Some(3)
        {
            continue;
        }

        // Second stmt: `if (rem != 0) { then_body } else { else_body }`
        let s1 = if_inner[inner_spans[1].0..inner_spans[1].1].trim();
        if !s1.starts_with("if") {
            continue;
        }
        let Some(op1) = s1.find('(') else {
            continue;
        };
        let Some(cp1) = find_matching(s1, op1, '(', ')') else {
            continue;
        };
        let cond1 = strip_outer_parens(&s1[op1 + 1..cp1]);
        let Some((lhs1, rhs1)) = cond1.split_once("!=") else {
            continue;
        };
        if strip_outer_parens(lhs1) != rem_var || !is_zero_like(rhs1) {
            continue;
        }

        let after1 = s1[cp1 + 1..].trim();
        let Some(ob1) = after1.find('{') else {
            continue;
        };
        let Some(cb1) = find_matching(after1, ob1, '{', '}') else {
            continue;
        };
        let then_body = &after1[ob1 + 1..cb1];

        let rest_else = after1[cb1 + 1..].trim();
        let Some(after_else) = rest_else.strip_prefix("else") else {
            continue;
        };
        let after_else = after_else.trim();
        if !after_else.starts_with('{') || !after_else.ends_with('}') {
            continue;
        }
        let else_body = &after_else[1..after_else.len() - 1];

        let Some((_rem_stmts, idx_var, ptr_var, acc_var, mask)) =
            parse_rem_loop(then_body, rem_var)
        else {
            continue;
        };

        if !verify_unrolled_else_loop(else_body, &idx_var, &ptr_var, &acc_var, len_expr) {
            continue;
        }

        // Check if the statement immediately preceding `if (len > 0)` is `<idx_var> = 0;`.
        let mut idx_init_span = None;
        if s_idx > 0 {
            let (pa, pb) = spans[s_idx - 1];
            let prev = body[pa..pb].trim().trim_end_matches(';').trim();
            if let Some(peq) = find_top_level_op_last(prev, "=") {
                if prev[..peq].trim() == idx_var && parse_int(&prev[peq + 1..]) == Some(0) {
                    idx_init_span = Some((pa, pb));
                }
            }
        }

        return Some(PeeledSumMatch {
            if_span: (a, b),
            idx_init_span,
            len_expr: len_expr.to_string(),
            rem_var: rem_var.to_string(),
            idx_var,
            ptr_var,
            acc_var,
            mask,
        });
    }
    None
}

/// Drop a local declaration line like `    s32 temp_a3;\n` if `var` is unused elsewhere in `body`.
fn drop_unused_local_decl(body: &str, var: &str) -> String {
    let mut decl_line_idx = None;
    let lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut use_count = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        if contains_ident(line, var) {
            use_count += 1;
            let trimmed = line.trim();
            if trimmed.ends_with(&format!(" {var};")) || trimmed.ends_with(&format!("*{var};")) {
                decl_line_idx = Some(idx);
            }
        }
    }
    if use_count == 1 {
        if let Some(di) = decl_line_idx {
            let mut out = String::with_capacity(body.len());
            for (idx, line) in lines.iter().enumerate() {
                if idx != di {
                    out.push_str(line);
                }
            }
            return out;
        }
    }
    body.to_string()
}

/// Retype a local declaration `    <old_type> <var>;\n` to `    <new_type> <var>;\n`.
fn retype_local_decl(body: &str, var: &str, new_ty: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut replaced = false;
    for line in body.split_inclusive('\n') {
        if !replaced {
            let trimmed = line.trim();
            if trimmed.ends_with(&format!(" {var};")) && !trimmed.contains('=') {
                let indent_len = line.len() - line.trim_start().len();
                let indent = &line[..indent_len];
                let newline = if line.ends_with('\n') { "\n" } else { "" };
                out.push_str(&format!("{indent}{new_ty} {var};{newline}"));
                replaced = true;
                continue;
            }
        }
        out.push_str(line);
    }
    out
}

/// Simplify `return <acc> & <mask>;` -> `return <acc>;`.
fn simplify_return_mask(body: &str, acc_var: &str, mask: &str) -> String {
    let mut out = String::with_capacity(body.len());
    for line in body.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("return") {
            let expr = rest.trim().trim_end_matches(';').trim();
            let expr = strip_outer_parens(expr);
            if let Some(amp) = find_top_level_op_last(expr, "&") {
                if strip_outer_parens(&expr[..amp]) == acc_var
                    && strip_outer_parens(&expr[amp + 1..]) == mask
                {
                    let indent_len = line.len() - line.trim_start().len();
                    let indent = &line[..indent_len];
                    let newline = if line.ends_with('\n') { "\n" } else { "" };
                    out.push_str(&format!("{indent}return {acc_var};{newline}"));
                    continue;
                }
            }
        }
        out.push_str(line);
    }
    out
}

/// Strip dead `typedef struct { ... } __repair_record_<ptr>;` before the function if unreferenced.
fn strip_unused_repair_record(full_src: &str, ptr_var: &str) -> String {
    let record_name = format!("__repair_record_{ptr_var}");
    let Some(pos) = full_src.find(&record_name) else {
        return full_src.to_string();
    };
    // Only strip if it appears exactly once (just its typedef).
    if full_src[pos + record_name.len()..].contains(&record_name) {
        return full_src.to_string();
    }
    let Some(td_start) = full_src[..pos].rfind("typedef struct") else {
        return full_src.to_string();
    };
    let Some(semi) = full_src[pos..].find(';') else {
        return full_src.to_string();
    };
    let mut end = pos + semi + 1;
    if full_src.as_bytes().get(end) == Some(&b'\n') {
        end += 1;
    }
    let mut out = String::with_capacity(full_src.len());
    out.push_str(&full_src[..td_start]);
    out.push_str(&full_src[end..]);
    out
}

/// Narrow the function's return type from `s32`/`u32`/`int` to `new_ret` (e.g. `u16` or `u8`).
fn narrow_return_type(full_src: &str, fn_name: &str, new_ret: &str) -> Option<String> {
    let sig_pat = format!("{fn_name}(");
    let fn_pos = full_src.find(&sig_pat)?;
    let line_start = full_src[..fn_pos].rfind('\n').map_or(0, |i| i + 1);
    let ret_slice = full_src[line_start..fn_pos].trim();
    if !matches!(ret_slice, "s32" | "u32" | "int" | "unsigned int") {
        return None;
    }
    let mut out = String::with_capacity(full_src.len());
    out.push_str(&full_src[..line_start]);
    out.push_str(new_ret);
    out.push(' ');
    out.push_str(&full_src[fn_pos..]);
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    if part.opening + 1 >= part.end {
        return vec![];
    }
    let inner_start = part.opening + 1;
    let Some(inner_end) = clean[inner_start..part.end]
        .iter()
        .rposition(|&c| c == '}')
        .map(|off| inner_start + off)
    else {
        return vec![];
    };
    let body_str = to_string(&clean[inner_start..inner_end]);
    let fn_name = to_string(name);

    let Some(m) = find_peeled_sum_loop(&body_str) else {
        return vec![];
    };

    // Determine indentation of the `if (len > 0)` line.
    let line_start = body_str[..m.if_span.0].rfind('\n').map_or(0, |i| i + 1);
    let indent = &body_str[line_start..m.if_span.0];
    let replace_start = m.idx_init_span.map_or(m.if_span.0, |(a, _)| a);
    let replace_end = m.if_span.1;

    let build_body = |loop_lines: &str, acc_ty: Option<&str>, strip_ret_mask: bool| -> String {
        let mut new_body = String::with_capacity(body_str.len());
        new_body.push_str(&body_str[..replace_start]);
        new_body.push_str(loop_lines);
        new_body.push_str(&body_str[replace_end..]);
        let mut new_body = drop_unused_local_decl(&new_body, &m.rem_var);
        if let Some(ty) = acc_ty {
            new_body = retype_local_decl(&new_body, &m.acc_var, ty);
        }
        if strip_ret_mask {
            if let Some(ref mask) = m.mask {
                new_body = simplify_return_mask(&new_body, &m.acc_var, mask);
            }
        }
        new_body
    };

    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut push_full = |full: String| {
        let cleaned = strip_unused_repair_record(&full, &m.ptr_var);
        let chars = cs(&cleaned);
        if chars != source && seen.insert(chars.clone()) {
            out.push((cs(FAMILY), chars));
        }
    };

    let masked_loop = if let Some(ref mask) = m.mask {
        format!(
            "for ({idx} = 0; {idx} < {len}; {idx}++) {{\n\
             {indent}    {acc} += *{ptr}++;\n\
             {indent}    {acc} &= {mask};\n\
             {indent}}}",
            idx = m.idx_var,
            len = m.len_expr,
            acc = m.acc_var,
            ptr = m.ptr_var,
            mask = mask,
            indent = indent,
        )
    } else {
        format!(
            "for ({idx} = 0; {idx} < {len}; {idx}++) {{\n\
             {indent}    {acc} += *{ptr}++;\n\
             {indent}}}",
            idx = m.idx_var,
            len = m.len_expr,
            acc = m.acc_var,
            ptr = m.ptr_var,
            indent = indent,
        )
    };

    // Variant 1 (highest priority for masked byte-sum loops like libultra __osSumcalc):
    // Narrow return type to `u16` (0xFFFF) or `u8` (0xFF), `u32` accumulator, explicit `acc &= MASK;`, `return acc;`.
    if let Some(ref mask) = m.mask {
        let narrow_ty = match parse_int(mask) {
            Some(0xFFFF) => Some("u16"),
            Some(0xFF) => Some("u8"),
            _ => None,
        };
        if let Some(nt) = narrow_ty {
            let b1 = build_body(&masked_loop, Some("u32"), true);
            let full1 = to_string(&edit(source, &[(inner_start, inner_end, cs(&b1))]));
            if let Some(narrowed) = narrow_return_type(&full1, &fn_name, nt) {
                push_full(narrowed);
            } else {
                push_full(full1);
            }
        }
    }

    // Variant 2: Keep original return type, `u32` accumulator with explicit mask (or unmasked).
    let b2 = build_body(&masked_loop, Some("u32"), false);
    let full2 = to_string(&edit(source, &[(inner_start, inner_end, cs(&b2))]));
    push_full(full2);

    // Variant 3 (when masked): Narrow accumulator type (`u16` / `u8`) without explicit `acc &= MASK;` in body.
    if let Some(ref mask) = m.mask {
        let narrow_ty = match parse_int(mask) {
            Some(0xFFFF) => Some("u16"),
            Some(0xFF) => Some("u8"),
            _ => None,
        };
        if let Some(nt) = narrow_ty {
            let plain_loop = format!(
                "for ({idx} = 0; {idx} < {len}; {idx}++) {{\n\
                 {indent}    {acc} += *{ptr}++;\n\
                 {indent}}}",
                idx = m.idx_var,
                len = m.len_expr,
                acc = m.acc_var,
                ptr = m.ptr_var,
                indent = indent,
            );
            let b3 = build_body(&plain_loop, Some(nt), true);
            let full3 = to_string(&edit(source, &[(inner_start, inner_end, cs(&b3))]));
            if let Some(narrowed) = narrow_return_type(&full3, &fn_name, nt) {
                push_full(narrowed);
            } else {
                push_full(full3);
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_sum_loop.variants" => {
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
    fn rerolls_m2c_peeled_byte_sum_loop() {
        let src = cs(
            "s32 __osSumcalc(u8 *arg0, s32 arg1) {\n\
    s32 temp_a3;\n\
    s32 var_a2;\n\
    s32 var_v1;\n\
    u8 *var_v0;\n\
\n\
    var_v1 = 0;\n\
    var_v0 = arg0;\n\
    var_a2 = 0;\n\
    if (arg1 > 0) {\n\
        temp_a3 = arg1 & 3;\n\
        if (temp_a3 != 0) {\n\
            do {\n\
                var_a2 += 1;\n\
                var_v1 = (var_v1 + *var_v0) & 0xFFFF;\n\
                var_v0 += 1;\n\
            } while (temp_a3 != var_a2);\n\
            if (var_a2 != arg1) {\n\
                goto loop_4;\n\
            }\n\
        } else {\n\
            do {\n\
loop_4:\n\
                var_a2 += 4;\n\
                var_v1 = (var_v1 + M2C_FIELD(var_v0, u8 *, 0) + M2C_FIELD(var_v0, u8 *, 1) + M2C_FIELD(var_v0, u8 *, 2) + M2C_FIELD(var_v0, u8 *, 3)) & 0xFFFF;\n\
                var_v0 += 4;\n\
            } while (var_a2 != arg1);\n\
        }\n\
    }\n\
    return var_v1 & 0xFFFF;\n\
}\n",
        );
        let res = variants(&src, &cs("__osSumcalc"));
        assert!(!res.is_empty(), "expected variants");
        let v0 = to_string(&res[0].1);
        assert!(v0.contains("u16 __osSumcalc(u8 *arg0, s32 arg1)"), "v0:\n{v0}");
        assert!(v0.contains("u32 var_v1;"), "v0:\n{v0}");
        assert!(!v0.contains("temp_a3"), "v0 should drop unused temp_a3:\n{v0}");
        assert!(v0.contains("for (var_a2 = 0; var_a2 < arg1; var_a2++)"), "v0:\n{v0}");
        assert!(v0.contains("var_v1 += *var_v0++;"), "v0:\n{v0}");
        assert!(v0.contains("var_v1 &= 0xFFFF;"), "v0:\n{v0}");
        assert!(v0.contains("return var_v1;"), "v0:\n{v0}");
    }

    #[test]
    fn rerolls_scaffolded_saved_best_sum_loop() {
        let src = cs(
            "typedef struct \n\
{\n\
  unsigned char field_0;\n\
  unsigned char field_1;\n\
  unsigned char field_2;\n\
  unsigned char field_3;\n\
} __repair_record_var_v0;\n\
s32 __osSumcalc(u8 *arg0, s32 arg1)\n\
{\n\
  s32 temp_a3;\n\
  s32 var_a2;\n\
  unsigned short var_v1;\n\
  u8 *var_v0;\n\
  var_v1 = 0;\n\
  var_v0 = arg0;\n\
  var_a2 = 0;\n\
  if (arg1 > 0)\n\
  {\n\
    temp_a3 = arg1 & 3;\n\
    if (temp_a3 != ((*var_v0) * 0))\n\
    {\n\
      __repair_rows:\n\
      {\n\
        var_a2 += 1;\n\
        var_v1 = (((unsigned long long) var_v1) + (*var_v0)) & 0xFFFF;\n\
        var_v0 += 1;\n\
      }\n\
\n\
      if ((temp_a3 ^ 0) != (var_a2 & 0xFFu))\n\
      {\n\
        goto __repair_rows;\n\
      }\n\
      if (var_a2 != arg1)\n\
      {\n\
        goto loop_4;\n\
      }\n\
    }\n\
    else\n\
    {\n\
      do\n\
      {\n\
        loop_4:\n\
        var_a2 += 4;\n\
\n\
        var_v1 = ((((((var_v1 + ((__repair_record_var_v0 *) var_v0)->field_0) & 0xFFu) + ((__repair_record_var_v0 *) var_v0)->field_1) ^ 0) + ((__repair_record_var_v0 *) var_v0)->field_2) + ((__repair_record_var_v0 *) var_v0)->field_3) & 0xFFFF;\n\
        var_v0 += 4;\n\
      }\n\
      while (var_a2 != arg1);\n\
    }\n\
  }\n\
  return var_v1 & 0xFFFF;\n\
}\n",
        );
        let res = variants(&src, &cs("__osSumcalc"));
        assert!(!res.is_empty(), "expected variants");
        let v0 = to_string(&res[0].1);
        assert!(!v0.contains("__repair_record_var_v0"), "should strip dead record:\n{v0}");
        assert!(v0.contains("u16 __osSumcalc(u8 *arg0, s32 arg1)"), "v0:\n{v0}");
        assert!(v0.contains("for (var_a2 = 0; var_a2 < arg1; var_a2++)"), "v0:\n{v0}");
        assert!(v0.contains("var_v1 += *var_v0++;"), "v0:\n{v0}");
        assert!(v0.contains("var_v1 &= 0xFFFF;"), "v0:\n{v0}");
    }

    #[test]
    fn ignores_non_sum_peeled_loop() {
        let src = cs(
            "s32 foo(u8 *arg0, s32 arg1) {\n\
    s32 i;\n\
    s32 sum = 0;\n\
    for (i = 0; i < arg1; i++) {\n\
        sum += arg0[i];\n\
    }\n\
    return sum;\n\
}\n",
        );
        assert!(variants(&src, &cs("foo")).is_empty());
    }
}
