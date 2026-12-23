//! Rust-only repair: re-roll an IDO `-O2` 4x-unrolled scalar store loop (0..=3
//! prologue stores + `i = R; p = base + R*S;` + unrolled `while (1) { if (i != N) ... }` /
//! `while` / `do-while` body) back into a single indexed `for (i = 0; i < N; i++)` loop.
//!
//! Under `ido-7.1-ncc -O2` (`edgcpfe` C++), a fixed-count store loop such as:
//! ```c
//! for (i = 0; i < 27; i++) {
//!     *(s32 *)(arg0 + 0x304 + i * 4) = 0xFFFF;
//! }
//! ```
//! is unrolled 4x into 3 prologue stores (`0x304`, `0x308`, `0x30C`) plus a 6-iteration
//! 4-store loop (`i = 3; p2 = arg0 + 0xC; ... i += 4; p2 += 0x10;`). When `m2c` or a
//! saved best keeps the unrolled loop (or pairs it with a preceding pointer-walk
//! `do-while` loop and `void` extern declarations for `void *` base/member constructors),
//! re-rolling the loop(s) and aligning the constructor return types recovers the exact
//! target instructions and register allocation (`180 -> 80 -> 0` on `func_80311A44` in
//! `aero-fighters-assaul`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_unrolled_store_loop",
    families: &["ido_unrolled_store_loop"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_unrolled_store_loop";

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

fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim();
    if let Some(neg) = s.strip_prefix('-') {
        parse_int(neg).map(|v| -v)
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

fn format_hex_or_dec(v: i64) -> String {
    if v >= 16 {
        format!("0x{:X}", v)
    } else {
        format!("{}", v)
    }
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

#[derive(Clone, Debug, PartialEq, Eq)]
struct StoreStmt {
    ptr: String,
    elem_ty: String,
    offset: i64,
    value: String,
}

/// Parse `*(T *)(ptr + off) = val;` or `*(T *)((u8 *)ptr + off) = val;` or
/// `M2C_FIELD(ptr, T *, off) = val;`.
fn parse_store_stmt(stmt: &str) -> Option<StoreStmt> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    let eq_pos = find_top_level_eq(s)?;
    let lhs = s[..eq_pos].trim();
    let val = s[eq_pos + 1..].trim();
    if val.is_empty() {
        return None;
    }
    let (ptr, elem_ty, offset) = parse_field_lhs(lhs)?;
    Some(StoreStmt {
        ptr,
        elem_ty,
        offset,
        value: val.to_string(),
    })
}

fn find_top_level_eq(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'=' if depth == 0 => {
                let prev = if i > 0 { bytes[i - 1] } else { 0 };
                let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                if !matches!(prev, b'=' | b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'&' | b'|' | b'^')
                    && next != b'='
                {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_field_lhs(lhs: &str) -> Option<(String, String, i64)> {
    let lhs = lhs.trim();
    if let Some(rest) = lhs.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if !rest.starts_with('(') {
            return None;
        }
        let close = find_matching(rest, 0, '(', ')')?;
        if close + 1 != rest.len() {
            return None;
        }
        let args = split_top_level_commas(&rest[1..close]);
        if args.len() != 3 {
            return None;
        }
        let ptr = args[0].trim();
        let ty_ptr = args[1].trim().strip_suffix('*')?.trim();
        let off = parse_int(args[2].trim())?;
        if !is_ident(ptr) || ty_ptr.is_empty() {
            return None;
        }
        return Some((ptr.to_string(), ty_ptr.to_string(), off));
    }

    let rest = lhs.strip_prefix('*')?.trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    let close_cast = find_matching(rest, 0, '(', ')')?;
    let cast_inner = rest[1..close_cast].trim();
    let elem_ty = cast_inner.strip_suffix('*')?.trim();
    if elem_ty.is_empty() {
        return None;
    }
    let after = rest[close_cast + 1..].trim();
    let inner = if after.starts_with('(') && find_matching(after, 0, '(', ')') == Some(after.len() - 1) {
        after[1..after.len() - 1].trim()
    } else {
        after
    };
    let (ptr, off) = parse_ptr_plus_offset(inner)?;
    Some((ptr, elem_ty.to_string(), off))
}

fn split_top_level_commas(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0i32;
    let mut start = 0;
    for (idx, ch) in s.char_indices() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&s[start..idx]);
                start = idx + 1;
            }
            _ => {}
        }
    }
    parts.push(&s[start..]);
    parts
}

fn strip_ptr_cast(s: &str) -> &str {
    let mut cur = s.trim();
    loop {
        if cur.starts_with('(') {
            if let Some(close) = find_matching(cur, 0, '(', ')') {
                if close + 1 == cur.len() {
                    cur = cur[1..close].trim();
                    continue;
                }
                let cast = cur[1..close].trim();
                if cast.ends_with('*') {
                    cur = cur[close + 1..].trim();
                    continue;
                }
            }
        }
        break;
    }
    cur
}

fn parse_const_offset(s: &str) -> Option<i64> {
    let mut cur = s.trim();
    loop {
        if cur.starts_with('(') && find_matching(cur, 0, '(', ')') == Some(cur.len() - 1) {
            cur = cur[1..cur.len() - 1].trim();
            continue;
        }
        break;
    }
    if let Some(v) = parse_int(cur) {
        return Some(v);
    }
    if let Some((lhs, rhs)) = cur.split_once('*') {
        let a = parse_const_offset(lhs)?;
        let b = parse_const_offset(rhs)?;
        return a.checked_mul(b);
    }
    None
}

fn parse_ptr_plus_offset(expr: &str) -> Option<(String, i64)> {
    let expr = expr.trim();
    if let Some(plus_pos) = find_top_level_plus(expr) {
        let left = strip_ptr_cast(&expr[..plus_pos]);
        let right = expr[plus_pos + 1..].trim();
        if is_ident(left) {
            if let Some(off) = parse_const_offset(right) {
                return Some((left.to_string(), off));
            }
        }
    }
    let bare = strip_ptr_cast(expr);
    if is_ident(bare) {
        return Some((bare.to_string(), 0));
    }
    None
}

fn find_top_level_plus(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => depth -= 1,
            b'+' if depth == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

/// Parse `var += K;` -> `(var, K)` or `var++;` -> `(var, 1)`.
fn parse_add_assign(stmt: &str) -> Option<(String, i64)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some(v) = s.strip_suffix("++") {
        let v = v.trim();
        if is_ident(v) {
            return Some((v.to_string(), 1));
        }
    }
    if let Some(v) = s.strip_prefix("++") {
        let v = v.trim();
        if is_ident(v) {
            return Some((v.to_string(), 1));
        }
    }
    if let Some((lhs, rhs)) = s.split_once("+=") {
        let lhs = lhs.trim();
        if is_ident(lhs) {
            let k = parse_int(rhs.trim())?;
            return Some((lhs.to_string(), k));
        }
    }
    None
}

/// Parse `var = rhs;` -> `(var, rhs)`.
fn parse_simple_assign(stmt: &str) -> Option<(String, String)> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    let eq = find_top_level_eq(s)?;
    let lhs = s[..eq].trim();
    let rhs = s[eq + 1..].trim();
    if is_ident(lhs) && !rhs.is_empty() {
        Some((lhs.to_string(), rhs.to_string()))
    } else {
        None
    }
}

/// Split a block into top-level statement spans `(start, end)` relative to `block`.
fn split_block_stmts(block: &str) -> Vec<(usize, usize)> {
    let bytes = block.as_bytes();
    let n = bytes.len();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < n {
        while i < n && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        let mut paren = 0i32;
        let mut brace = 0i32;
        while i < n {
            match bytes[i] {
                b'(' => paren += 1,
                b')' => paren -= 1,
                b'{' => brace += 1,
                b'}' => {
                    brace -= 1;
                    if brace == 0 && paren == 0 {
                        i += 1;
                        // Check for `else { ... }` or `while (...);` after closing brace.
                        let mut j = i;
                        while j < n && bytes[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if block[j..].starts_with("else")
                            && block[j + 4..]
                                .chars()
                                .next()
                                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '_')
                        {
                            i = j + 4;
                            continue;
                        }
                        if block[start..].starts_with("do")
                            && block[start + 2..]
                                .chars()
                                .next()
                                .is_some_and(|c| c.is_ascii_whitespace() || c == '{')
                            && block[j..].starts_with("while")
                        {
                            i = j + 5;
                            continue;
                        }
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
        spans.push((start, i));
    }
    spans
}

struct UnrolledLoopMatch {
    counter: String,
    limit: i64,
    ptr_var: String,
    elem_ty: String,
    base_offset: i64,
    stride: i64,
    unroll_factor: i64,
    value: String,
}

fn match_unrolled_store_loop_stmt(stmt: &str) -> Option<UnrolledLoopMatch> {
    let s = stmt.trim();
    let (counter, limit, body_str) = if let Some(rest) = s.strip_prefix("while") {
        let rest = rest.trim_start();
        if !rest.starts_with('(') {
            return None;
        }
        let close_p = find_matching(rest, 0, '(', ')')?;
        let cond = rest[1..close_p].trim();
        let after = rest[close_p + 1..].trim();
        if !after.starts_with('{') || find_matching(after, 0, '{', '}') != Some(after.len() - 1) {
            return None;
        }
        let outer_body = after[1..after.len() - 1].trim();
        if cond == "1" {
            // `while (1) { if (i != N) { ... } else { break; } }`
            let if_rest = outer_body.strip_prefix("if")?.trim_start();
            if !if_rest.starts_with('(') {
                return None;
            }
            let if_close = find_matching(if_rest, 0, '(', ')')?;
            let if_cond = if_rest[1..if_close].trim();
            let (ctr, lim) = parse_ne_or_lt_cond(if_cond)?;
            let then_part = if_rest[if_close + 1..].trim();
            if !then_part.starts_with('{') {
                return None;
            }
            let then_close = find_matching(then_part, 0, '{', '}')?;
            let inner_body = then_part[1..then_close].trim();
            let tail = then_part[then_close + 1..].trim();
            let else_part = tail.strip_prefix("else")?.trim();
            let else_inner = if else_part.starts_with('{') && else_part.ends_with('}') {
                else_part[1..else_part.len() - 1].trim()
            } else {
                else_part
            };
            if else_inner != "break;" {
                return None;
            }
            (ctr, lim, inner_body)
        } else {
            let (ctr, lim) = parse_ne_or_lt_cond(cond)?;
            (ctr, lim, outer_body)
        }
    } else if let Some(rest) = s.strip_prefix("do") {
        if rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            return None;
        }
        let rest = rest.trim_start();
        if !rest.starts_with('{') {
            return None;
        }
        let close_b = find_matching(rest, 0, '{', '}')?;
        let inner_body = rest[1..close_b].trim();
        let after = rest[close_b + 1..].trim().strip_prefix("while")?.trim_start();
        if !after.starts_with('(') {
            return None;
        }
        let close_p = find_matching(after, 0, '(', ')')?;
        let cond = after[1..close_p].trim();
        if after[close_p + 1..].trim() != ";" {
            return None;
        }
        let (ctr, lim) = parse_ne_or_lt_cond(cond)?;
        (ctr, lim, inner_body)
    } else {
        return None;
    };

    let inner_spans = split_block_stmts(body_str);
    if inner_spans.len() < 4 {
        return None;
    }

    let mut stores = Vec::new();
    let mut ptr_step: Option<(String, i64)> = None;
    let mut ctr_step: Option<i64> = None;

    for (a, b) in inner_spans {
        let st = body_str[a..b].trim();
        if let Some(store) = parse_store_stmt(st) {
            stores.push(store);
        } else if let Some((var, step)) = parse_add_assign(st) {
            if var == counter {
                if ctr_step.is_some() {
                    return None;
                }
                ctr_step = Some(step);
            } else if ptr_step.is_none() {
                ptr_step = Some((var, step));
            } else {
                return None;
            }
        } else {
            return None;
        }
    }

    let u = stores.len() as i64;
    if u < 2 {
        return None;
    }
    let (ptr_var, p_step) = ptr_step?;
    let c_step = ctr_step?;
    if c_step != u {
        return None;
    }
    let first = &stores[0];
    if first.ptr != ptr_var {
        return None;
    }
    if p_step <= 0 || p_step % u != 0 {
        return None;
    }
    let stride = p_step / u;
    for (k, st) in stores.iter().enumerate() {
        if st.ptr != ptr_var
            || st.elem_ty != first.elem_ty
            || st.value != first.value
            || st.offset != first.offset + (k as i64) * stride
        {
            return None;
        }
    }

    Some(UnrolledLoopMatch {
        counter,
        limit,
        ptr_var,
        elem_ty: first.elem_ty.clone(),
        base_offset: first.offset,
        stride,
        unroll_factor: u,
        value: first.value.clone(),
    })
}

fn parse_ne_or_lt_cond(cond: &str) -> Option<(String, i64)> {
    let cond = cond.trim();
    if let Some((lhs, rhs)) = cond.split_once("!=") {
        let lhs = lhs.trim();
        let rhs = rhs.trim();
        if is_ident(lhs) {
            return Some((lhs.to_string(), parse_int(rhs)?));
        }
    }
    if let Some((lhs, rhs)) = cond.split_once('<') {
        if !rhs.starts_with('=') {
            let lhs = lhs.trim();
            let rhs = rhs.trim();
            if is_ident(lhs) {
                return Some((lhs.to_string(), parse_int(rhs)?));
            }
        }
    }
    None
}

fn leading_indent(s: &str, pos: usize) -> String {
    let line_start = s[..pos].rfind('\n').map(|p| p + 1).unwrap_or(0);
    s[line_start..pos]
        .chars()
        .take_while(|c| *c == ' ' || *c == '\t')
        .collect()
}

struct RerollResult {
    new_block: String,
    removed_ptr: String,
    counter: String,
    base_var: String,
}

/// Whether the `count` statements from `spans[first]` are the loop's peeled prologue stores
/// (`base[off + k*stride] = value`, `k = 0..count`).
fn prologue_matches(
    block: &str,
    spans: &[(usize, usize)],
    first: usize,
    count: usize,
    base_var: &str,
    m: &UnrolledLoopMatch,
) -> bool {
    (0..count).all(|k| {
        let (pa, pb) = spans[first + k];
        parse_store_stmt(&block[pa..pb]).is_some_and(|st| {
            st.ptr == base_var
                && st.elem_ty == m.elem_ty
                && st.value == m.value
                && st.offset == m.base_offset + (k as i64) * m.stride
        })
    })
}

/// The peeled prologue before an unrolled loop at `spans[idx]`: `(first statement, base)`.
///
/// Two layouts: IDO's own order (`rem` prologue stores, then `counter = rem;` and
/// `ptr = base + rem*stride;` in either order), and m2c's, which sets the counter before the
/// prologue stores (`counter = rem; stores...; ptr = base + rem*stride; do { counter += U; ... }`,
/// as an IDO 5.3 `-O2` word clear of 10 words came out).
fn find_prologue(block: &str, spans: &[(usize, usize)], idx: usize, m: &UnrolledLoopMatch) -> Option<(usize, String)> {
    let assign = |i: usize| parse_simple_assign(&block[spans[i].0..spans[i].1]);
    let rem_ok = |rem: i64| rem >= 0 && rem < m.limit && (m.limit - rem) % m.unroll_factor == 0;
    let base_of = |init: &str, rem: i64| {
        let (base, off) = parse_ptr_plus_offset(init)?;
        (off == rem * m.stride).then_some(base)
    };
    // IDO's order: stores, then the two assignments.
    if idx >= 2 {
        if let (Some((v1, r1)), Some((v2, r2))) = (assign(idx - 1), assign(idx - 2)) {
            let pair = if v1 == m.counter && v2 == m.ptr_var {
                Some((r1, r2))
            } else if v2 == m.counter && v1 == m.ptr_var {
                Some((r2, r1))
            } else {
                None
            };
            if let Some((rem_str, ptr_init)) = pair {
                if let Some(rem) = parse_int(&rem_str).filter(|r| rem_ok(*r)) {
                    if let Some(base) = base_of(&ptr_init, rem) {
                        let n = rem as usize;
                        if idx >= 2 + n && prologue_matches(block, spans, idx - 2 - n, n, &base, m) {
                            return Some((idx - 2 - n, base));
                        }
                    }
                }
            }
        }
    }
    // m2c's order: the counter first, then the stores, then the pointer.
    if idx >= 2 {
        let (pv, pinit) = assign(idx - 1)?;
        if pv != m.ptr_var {
            return None;
        }
        for n in 1..m.unroll_factor as usize {
            if idx < 2 + n {
                break;
            }
            let Some((cv, cinit)) = assign(idx - 2 - n) else {
                continue;
            };
            if cv != m.counter || parse_int(&cinit) != Some(n as i64) || !rem_ok(n as i64) {
                continue;
            }
            let Some(base) = base_of(&pinit, n as i64) else {
                continue;
            };
            if prologue_matches(block, spans, idx - 1 - n, n, &base, m) {
                return Some((idx - 2 - n, base));
            }
        }
    }
    None
}

/// The byte ranges of the contents of each brace group at the top level of `stmt`
/// (an `if`'s arms, a loop's body, a `switch`'s cases).
fn brace_groups(stmt: &str) -> Vec<(usize, usize)> {
    let bytes = stmt.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'{' {
            let Some(close) = find_matching(stmt, i, '{', '}') else {
                break;
            };
            out.push((i + 1, close));
            i = close + 1;
        } else {
            i += 1;
        }
    }
    out
}

/// Try to reroll an unrolled store loop inside a block (or any nested block: `if` arms,
/// `switch` cases, loop bodies). `one_line` writes the rerolled store on the `for` line:
/// IDO's output can depend on which statements share a line (an IDO 5.3 `-O2` function
/// matched only with `for (...) { store; }` on one line, 440 with the store on its own line;
/// a hypothesis, not read in the compiler's source).
fn try_reroll_in_block(block: &str, one_line: bool) -> Option<RerollResult> {
    let spans = split_block_stmts(block);

    // First try direct statements in this block.
    for idx in 0..spans.len() {
        let (ls, le) = spans[idx];
        let Some(m) = match_unrolled_store_loop_stmt(&block[ls..le]) else {
            continue;
        };
        let Some((first, base_var)) = find_prologue(block, &spans, idx, &m) else {
            continue;
        };
        let replace_start = spans[first].0;
        let replace_end = le;
        let indent = leading_indent(block, replace_start);
        let off_s = format_hex_or_dec(m.base_offset);
        let store = format!(
            "*({ty} *)({base} + {off} + {c} * {stride}) = {val};",
            ty = m.elem_ty,
            base = base_var,
            off = off_s,
            c = m.counter,
            stride = m.stride,
            val = m.value,
        );
        let for_loop = if one_line {
            format!("for ({c} = 0; {c} < {lim}; {c}++) {{ {store} }}", c = m.counter, lim = m.limit)
        } else {
            format!(
                "for ({c} = 0; {c} < {lim}; {c}++) {{\n{indent}    {store}\n{indent}}}",
                c = m.counter,
                lim = m.limit,
            )
        };
        let mut new_block = String::with_capacity(block.len());
        new_block.push_str(&block[..replace_start]);
        new_block.push_str(&for_loop);
        new_block.push_str(&block[replace_end..]);
        return Some(RerollResult {
            new_block,
            removed_ptr: m.ptr_var,
            counter: m.counter,
            base_var,
        });
    }

    // Otherwise recurse into nested blocks.
    for (sa, sb) in spans {
        for (ga, gb) in brace_groups(&block[sa..sb]) {
            let (inner_abs_start, inner_abs_end) = (sa + ga, sa + gb);
            if let Some(res) = try_reroll_in_block(&block[inner_abs_start..inner_abs_end], one_line) {
                let mut new_block = String::with_capacity(block.len());
                new_block.push_str(&block[..inner_abs_start]);
                new_block.push_str(&res.new_block);
                new_block.push_str(&block[inner_abs_end..]);
                return Some(RerollResult {
                    new_block,
                    removed_ptr: res.removed_ptr,
                    counter: res.counter,
                    base_var: res.base_var,
                });
            }
        }
    }
    None
}

/// Reroll a preceding counted pointer-walk `p = base; i = 0; do { i++; stores(p+off); p += S; } while (i < M);`
/// into `for (i = 0; i < M; i++) { stores(base + off + i * S); }`.
fn try_reroll_counted_dowhile(block: &str, counter: &str, base_var: &str) -> Option<(String, String)> {
    let spans = split_block_stmts(block);
    for idx in 2..spans.len() {
        let (ls, le) = spans[idx];
        let s = block[ls..le].trim();
        let Some(rest) = s.strip_prefix("do") else {
            continue;
        };
        if rest
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
        {
            continue;
        }
        let rest = rest.trim_start();
        if !rest.starts_with('{') {
            continue;
        }
        let Some(close_b) = find_matching(rest, 0, '{', '}') else {
            continue;
        };
        let inner = rest[1..close_b].trim();
        let Some(after) = rest[close_b + 1..].trim().strip_prefix("while") else {
            continue;
        };
        let after = after.trim_start();
        if !after.starts_with('(') {
            continue;
        }
        let Some(close_p) = find_matching(after, 0, '(', ')') else {
            continue;
        };
        let Some((cond_ctr, lim)) = parse_ne_or_lt_cond(after[1..close_p].trim()) else {
            continue;
        };
        if cond_ctr != counter || after[close_p + 1..].trim() != ";" {
            continue;
        }

        // Check `p = base;` and `i = 0;` right before the loop.
        let (s1a, s1b) = spans[idx - 1];
        let (s2a, s2b) = spans[idx - 2];
        let (Some((v1, r1)), Some((v2, r2))) = (
            parse_simple_assign(&block[s1a..s1b]),
            parse_simple_assign(&block[s2a..s2b]),
        ) else {
            continue;
        };
        let ptr_var = if v1 == counter && parse_int(&r1) == Some(0) && r2.trim() == base_var {
            v2
        } else if v2 == counter && parse_int(&r2) == Some(0) && r1.trim() == base_var {
            v1
        } else {
            continue;
        };

        let inner_spans = split_block_stmts(inner);
        let mut stores = Vec::new();
        let mut saw_ctr_inc = false;
        let mut ptr_stride: Option<i64> = None;
        let mut ok = true;
        for (a, b) in inner_spans {
            let st = inner[a..b].trim();
            if let Some(store) = parse_store_stmt(st) {
                if store.ptr != ptr_var {
                    ok = false;
                    break;
                }
                stores.push(store);
            } else if let Some((var, step)) = parse_add_assign(st) {
                if var == counter && step == 1 && !saw_ctr_inc {
                    saw_ctr_inc = true;
                } else if var == ptr_var && step > 0 && ptr_stride.is_none() {
                    ptr_stride = Some(step);
                } else {
                    ok = false;
                    break;
                }
            } else {
                ok = false;
                break;
            }
        }
        let Some(stride) = ptr_stride else {
            continue;
        };
        if !ok || !saw_ctr_inc || stores.is_empty() {
            continue;
        }

        let replace_start = s2a;
        let replace_end = le;
        let indent = leading_indent(block, replace_start);
        let mut for_loop = format!("for ({c} = 0; {c} < {lim}; {c}++) {{\n", c = counter, lim = lim);
        for st in &stores {
            let off_s = format_hex_or_dec(st.offset);
            for_loop.push_str(&format!(
                "{indent}    *({ty} *)({base} + {off} + {c} * {stride}) = {val};\n",
                indent = indent,
                ty = st.elem_ty,
                base = base_var,
                off = off_s,
                c = counter,
                stride = stride,
                val = st.value,
            ));
        }
        for_loop.push_str(&format!("{indent}}}", indent = indent));

        let mut new_block = String::with_capacity(block.len());
        new_block.push_str(&block[..replace_start]);
        new_block.push_str(&for_loop);
        new_block.push_str(&block[replace_end..]);
        return Some((new_block, ptr_var));
    }

    // Recurse into `if (...) { ... }`.
    for (sa, sb) in spans {
        let stmt = &block[sa..sb];
        let trimmed = stmt.trim_start();
        if let Some(rest) = trimmed.strip_prefix("if") {
            if rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let leading_ws = stmt.len() - trimmed.len();
            if let Some(open_p) = rest.find('(') {
                if let Some(close_p) = find_matching(rest, open_p, '(', ')') {
                    let after_p = &rest[close_p + 1..];
                    if let Some(open_b) = after_p.find('{') {
                        if let Some(close_b) = find_matching(after_p, open_b, '{', '}') {
                            let inner_abs_start = sa + leading_ws + 2 + close_p + 1 + open_b + 1;
                            let inner_abs_end = sa + leading_ws + 2 + close_p + 1 + close_b;
                            if let Some((nb, pv)) = try_reroll_counted_dowhile(
                                &block[inner_abs_start..inner_abs_end],
                                counter,
                                base_var,
                            ) {
                                let mut new_block = String::with_capacity(block.len());
                                new_block.push_str(&block[..inner_abs_start]);
                                new_block.push_str(&nb);
                                new_block.push_str(&block[inner_abs_end..]);
                                return Some((new_block, pv));
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Remove a local pointer declaration line like `    u8 *p2;\n` if `var` no longer appears in `body`.
fn drop_unused_local_decl(body: &str, var: &str) -> String {
    let mut lines: Vec<&str> = body.split_inclusive('\n').collect();
    let mut decl_idx = None;
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.ends_with(';') && !t.contains('=') && !t.contains('(') {
            let without_semi = t[..t.len() - 1].trim();
            if let Some(rest) = without_semi.strip_suffix(var) {
                let before = rest.trim_end();
                if before.ends_with('*') || before.ends_with(' ') || before.ends_with('\t') {
                    decl_idx = Some(idx);
                    break;
                }
            }
        }
    }
    let Some(di) = decl_idx else {
        return body.to_string();
    };
    let mut rest_text = String::new();
    for (idx, line) in lines.iter().enumerate() {
        if idx != di {
            rest_text.push_str(line);
        }
    }
    if contains_ident(&rest_text, var) {
        return body.to_string();
    }
    lines.remove(di);
    lines.concat()
}

/// Promote `extern void func_X(void *);` to `extern void *func_X(void *);` when `func_X`
/// is called on `base` or `base + off` inside a constructor-style `if ((base != NULL) || ...)`.
fn promote_ctor_callee_externs(full_src: &str, base_var: &str) -> Option<String> {
    if !full_src.contains(&format!("({base_var} != NULL) ||")) {
        return None;
    }
    let mut changed = false;
    let mut out = String::with_capacity(full_src.len() + 32);
    for line in full_src.split_inclusive('\n') {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("extern void ") {
            if !rest.starts_with('*') {
                if let Some(paren) = rest.find('(') {
                    let fname = rest[..paren].trim();
                    let args = rest[paren..].trim();
                    if is_ident(fname)
                        && args == "(void *);"
                        && (full_src.contains(&format!("{fname}({base_var})"))
                            || full_src.contains(&format!("{fname}({base_var} + ")))
                    {
                        let replaced = line.replacen("extern void ", "extern void *", 1);
                        out.push_str(&replaced);
                        changed = true;
                        continue;
                    }
                }
            }
        }
        out.push_str(line);
    }
    changed.then_some(out)
}

/// Make a C source compilable under C++ (`ido-7.1-ncc`) by adding an explicit `(u8 *)` cast
/// on `base = Malloc(...)` and wrapping with `#ifdef __cplusplus extern "C" { #endif`.
fn make_ncc_cpp_compat(full_src: &str, base_var: &str) -> Option<String> {
    if full_src.contains("extern \"C\"") {
        return None;
    }
    let pat = format!("({base_var} = ");
    let mut updated = full_src.to_string();
    if let Some(pos) = updated.find(&pat) {
        let after = &updated[pos + pat.len()..];
        if !after.starts_with('(') {
            // Insert `(u8 *)` cast if parameter is `u8 *base_var`.
            if updated.contains(&format!("u8 *{base_var}")) || updated.contains(&format!("u8 * {base_var}")) {
                updated.insert_str(pos + pat.len(), "(u8 *)");
            }
        }
    }
    let wrapped = format!(
        "#ifdef __cplusplus\nextern \"C\" {{\n#endif\n{}\n#ifdef __cplusplus\n}}\n#endif\n",
        updated.trim_end()
    );
    Some(wrapped)
}

struct StraightlineReroll {
    do_while_block: String,
    for_block: String,
    removed_ptr: String,
    counter: String,
}

fn pick_fresh_counter(body: &str, base_var: &str) -> String {
    for cand in ["i", "idx", "k", "n", "loop_i"] {
        if cand != base_var && !contains_ident(body, cand) {
            return cand.to_string();
        }
    }
    "loop_idx".to_string()
}

/// Reroll a straight-line 1-trip IDO 4x-unrolled store loop (e.g. N=5..7: `rem` prologue stores
/// through `base`, then `ptr = base + rem * stride;`, then `U >= 2` uniform stores through `ptr`)
/// back into both `do-while` and `for` loops.
fn try_reroll_straightline_in_block(block: &str, full_body: &str) -> Option<StraightlineReroll> {
    let spans = split_block_stmts(block);

    for idx in 1..spans.len() {
        let (as_, ae) = spans[idx];
        let Some((ptr_var, rhs)) = parse_simple_assign(&block[as_..ae]) else {
            continue;
        };
        let Some((base_var, ptr_off)) = parse_ptr_plus_offset(&rhs) else {
            continue;
        };
        if ptr_off <= 0 || ptr_var == base_var {
            continue;
        }

        // Collect contiguous uniform stores through `ptr_var` immediately after `idx`.
        let mut tail_stores: Vec<StoreStmt> = Vec::new();
        for &(sa, sb) in &spans[idx + 1..] {
            let Some(st) = parse_store_stmt(&block[sa..sb]) else {
                break;
            };
            if st.ptr != ptr_var {
                break;
            }
            if let Some(first) = tail_stores.first() {
                if st.elem_ty != first.elem_ty || st.value != first.value {
                    break;
                }
            }
            tail_stores.push(st);
        }
        let u = tail_stores.len() as i64;
        if u < 2 {
            continue;
        }
        let stride = tail_stores[1].offset - tail_stores[0].offset;
        if stride <= 0 || ptr_off % stride != 0 {
            continue;
        }
        let base_off = tail_stores[0].offset;
        if !tail_stores
            .iter()
            .enumerate()
            .all(|(k, st)| st.offset == base_off + (k as i64) * stride)
        {
            continue;
        }
        let rem = ptr_off / stride;
        let rem_usize = rem as usize;
        if rem < 1 || idx < rem_usize {
            continue;
        }

        let elem_ty = &tail_stores[0].elem_ty;
        let value = &tail_stores[0].value;
        let mut prologue_ok = true;
        for k in 0..rem_usize {
            let (pa, pb) = spans[idx - rem_usize + k];
            let Some(st) = parse_store_stmt(&block[pa..pb]) else {
                prologue_ok = false;
                break;
            };
            if st.ptr != base_var
                || st.elem_ty != *elem_ty
                || st.value != *value
                || st.offset != base_off + (k as i64) * stride
            {
                prologue_ok = false;
                break;
            }
        }
        if !prologue_ok {
            continue;
        }

        let limit = rem + u;
        let counter = pick_fresh_counter(full_body, &base_var);
        let replace_start = spans[idx - rem_usize].0;
        let replace_end = spans[idx + tail_stores.len()].1;
        let indent = leading_indent(block, replace_start);
        let addr_expr = if base_off == 0 {
            format!("(u8 *){base_var} + {counter} * {stride}")
        } else {
            let off_s = format_hex_or_dec(base_off);
            format!("(u8 *){base_var} + {off_s} + {counter} * {stride}")
        };
        let store_line = format!("*({elem_ty} *)({addr_expr}) = {value};");

        let do_while_loop = format!(
            "{counter} = 0;\n\
             {indent}do {{\n\
             {indent}    {store_line}\n\
             {indent}    {counter}++;\n\
             {indent}}} while ({counter} < {limit});"
        );
        let for_loop = format!(
            "for ({counter} = 0; {counter} < {limit}; {counter}++) {{\n\
             {indent}    {store_line}\n\
             {indent}}}"
        );

        let mut do_while_block = String::with_capacity(block.len());
        do_while_block.push_str(&block[..replace_start]);
        do_while_block.push_str(&do_while_loop);
        do_while_block.push_str(&block[replace_end..]);

        let mut for_block = String::with_capacity(block.len());
        for_block.push_str(&block[..replace_start]);
        for_block.push_str(&for_loop);
        for_block.push_str(&block[replace_end..]);

        return Some(StraightlineReroll {
            do_while_block,
            for_block,
            removed_ptr: ptr_var,
            counter,
        });
    }

    // Recurse into `if (...) { ... }` blocks.
    for (sa, sb) in spans {
        let stmt = &block[sa..sb];
        let trimmed = stmt.trim_start();
        if let Some(rest) = trimmed.strip_prefix("if") {
            if rest
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
            {
                continue;
            }
            let leading_ws = stmt.len() - trimmed.len();
            if let Some(open_p) = rest.find('(') {
                if let Some(close_p) = find_matching(rest, open_p, '(', ')') {
                    let after_p = &rest[close_p + 1..];
                    if let Some(open_b) = after_p.find('{') {
                        if let Some(close_b) = find_matching(after_p, open_b, '{', '}') {
                            let inner_abs_start = sa + leading_ws + 2 + close_p + 1 + open_b + 1;
                            let inner_abs_end = sa + leading_ws + 2 + close_p + 1 + close_b;
                            if let Some(res) = try_reroll_straightline_in_block(
                                &block[inner_abs_start..inner_abs_end],
                                full_body,
                            ) {
                                let mut do_while_block = String::with_capacity(block.len());
                                do_while_block.push_str(&block[..inner_abs_start]);
                                do_while_block.push_str(&res.do_while_block);
                                do_while_block.push_str(&block[inner_abs_end..]);

                                let mut for_block = String::with_capacity(block.len());
                                for_block.push_str(&block[..inner_abs_start]);
                                for_block.push_str(&res.for_block);
                                for_block.push_str(&block[inner_abs_end..]);

                                return Some(StraightlineReroll {
                                    do_while_block,
                                    for_block,
                                    removed_ptr: res.removed_ptr,
                                    counter: res.counter,
                                });
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

/// Replace an unused local declaration with `s32 counter;`, or prepend `s32 counter;` to the body.
fn replace_or_insert_counter_decl(body: &str, unused_var: &str, counter: &str) -> String {
    let mut lines: Vec<String> = body.split_inclusive('\n').map(|s| s.to_string()).collect();
    let mut decl_idx = None;
    for (idx, line) in lines.iter().enumerate() {
        let t = line.trim();
        if t.ends_with(';') && !t.contains('=') && !t.contains('(') {
            let without_semi = t[..t.len() - 1].trim();
            if let Some(rest) = without_semi.strip_suffix(unused_var) {
                let before = rest.trim_end();
                if before.ends_with('*') || before.ends_with(' ') || before.ends_with('\t') {
                    decl_idx = Some(idx);
                    break;
                }
            }
        }
    }
    if let Some(di) = decl_idx {
        let mut rest_text = String::new();
        for (idx, line) in lines.iter().enumerate() {
            if idx != di {
                rest_text.push_str(line);
            }
        }
        if !contains_ident(&rest_text, unused_var) {
            let indent: String = lines[di]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            lines[di] = format!("{indent}s32 {counter};\n");
            return lines.concat();
        }
    }
    if let Some(nl) = body.find('\n') {
        let mut out = String::with_capacity(body.len() + 24);
        out.push_str(&body[..nl + 1]);
        out.push_str(&format!("    s32 {counter};\n"));
        out.push_str(&body[nl + 1..]);
        out
    } else {
        format!(" s32 {counter}; {body}")
    }
}

/// `new`, made from the blanked body `clean`, with the comments and strings of the lines it kept (`raw`) written back.
fn with_comments(raw: &[char], clean: &str, new: &str) -> Vec<char> {
    let raw = to_string(raw);
    let (kept, old, now): (Vec<&str>, Vec<&str>, Vec<&str>) =
        (raw.split('\n').collect(), clean.split('\n').collect(), new.split('\n').collect());
    if kept.len() != old.len() {
        return cs(new);
    }
    // the longest run of lines both have, in order
    let mut common = vec![vec![0u32; now.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..now.len()).rev() {
            common[i][j] = if old[i] == now[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    let (mut i, mut lines) = (0, Vec::with_capacity(now.len()));
    for (j, line) in now.iter().enumerate() {
        while i < old.len() && old[i] != *line && common[i + 1][j] >= common[i][j + 1] && common[i][j] > 0 {
            i += 1;
        }
        if i < old.len() && old[i] == *line {
            lines.push(kept[i]);
            i += 1;
        } else {
            lines.push(line);
        }
    }
    let whole = cs(&lines.join("\n"));
    // (half of a comment over several lines would be another program)
    if to_string(&super::csource::blank(&whole)) == new { whole } else { cs(new) }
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

    let whole = |new: &str| with_comments(&source[inner_start..inner_end], &body_str, new);

    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let Some(r1) = try_reroll_in_block(&body_str, false) else {
        if let Some(sr) = try_reroll_straightline_in_block(&body_str, &body_str) {
            let dw_body = replace_or_insert_counter_decl(&sr.do_while_block, &sr.removed_ptr, &sr.counter);
            let for_body = replace_or_insert_counter_decl(&sr.for_block, &sr.removed_ptr, &sr.counter);
            push(edit(source, &[(inner_start, inner_end, whole(&dw_body))]));
            push(edit(source, &[(inner_start, inner_end, whole(&for_body))]));
        }
        return out;
    };

    let body1 = drop_unused_local_decl(&r1.new_block, &r1.removed_ptr);

    // 1. Reroll the unrolled store loop alone.
    let cand1 = edit(source, &[(inner_start, inner_end, whole(&body1))]);
    push(cand1.clone());
    // 1b. The same loop with its store on the `for` line (IDO can depend on the line split).
    if let Some(r1_line) = try_reroll_in_block(&body_str, true) {
        let body = drop_unused_local_decl(&r1_line.new_block, &r1_line.removed_ptr);
        push(edit(source, &[(inner_start, inner_end, whole(&body))]));
        // 1c. And the loop's pointer still declared: an unused local keeps its home in IDO's frame (68 -> 0 on the same function).
        push(edit(source, &[(inner_start, inner_end, whole(&r1_line.new_block))]));
    }

    // 2. Also reroll a preceding counted pointer-walk do-while loop sharing the counter.
    let mut best_full = to_string(&cand1);
    if let Some((body2_raw, removed_p1)) = try_reroll_counted_dowhile(&body1, &r1.counter, &r1.base_var) {
        let body2 = drop_unused_local_decl(&body2_raw, &removed_p1);
        let cand2 = edit(source, &[(inner_start, inner_end, whole(&body2))]);
        best_full = to_string(&cand2);
        push(cand2);
    }

    // 3. Promote `extern void ctor(void *);` -> `extern void *ctor(void *);` for C++ ctor pattern.
    if let Some(promoted) = promote_ctor_callee_externs(&best_full, &r1.base_var) {
        push(cs(&promoted));
        // 4. C++ (`ido-7.1-ncc`) compatible wrapper with `extern "C"` and `(u8 *)` cast.
        if let Some(ncc_src) = make_ncc_cpp_compat(&promoted, &r1.base_var) {
            push(cs(&ncc_src));
        }
    } else if let Some(ncc_src) = make_ncc_cpp_compat(&best_full, &r1.base_var) {
        push(cs(&ncc_src));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_store_loop.variants" => {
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
    fn rerolls_four_way_unrolled_store_loop_and_ctor_forms() {
        let src = cs(
            "extern void *func_802C676C(s32);\n\
extern void func_802D3CB0(void *);\n\
extern void func_803172C4(void *);\n\
extern s32 D_80346EA0;\n\
extern void *SystemHeap_Malloc(s32);\n\
\n\
void *func_80311A44(u8 *arg0) {\n\
    s32 i;\n\
    u8 *p;\n\
    u8 *p2;\n\
\n\
    if ((arg0 != NULL) || ((arg0 = SystemHeap_Malloc(0x380)) != NULL)) {\n\
        func_803172C4(arg0);\n\
        *(s32 *)(arg0 + 0x1A0) = (s32)&D_80346EA0;\n\
        func_802D3CB0(arg0 + 0x1A4);\n\
        p = arg0;\n\
        i = 0;\n\
        do {\n\
            i++;\n\
            *(s32 *)(p + 0x290) = 0xFFFF;\n\
            *(f32 *)(p + 0x2AC) = 0.0f;\n\
            *(f32 *)(p + 0x2C8) = 0.0f;\n\
            p += 4;\n\
        } while (i < 7);\n\
        *(s32 *)(arg0 + 0x304) = 0xFFFF;\n\
        *(s32 *)(arg0 + 0x308) = 0xFFFF;\n\
        *(s32 *)(arg0 + 0x30C) = 0xFFFF;\n\
        i = 3;\n\
        p2 = arg0 + 0xC;\n\
        while (1) {\n\
            if (i != 0x1B) {\n\
                *(s32 *)(p2 + 0x304) = 0xFFFF;\n\
                *(s32 *)(p2 + 0x308) = 0xFFFF;\n\
                *(s32 *)(p2 + 0x30C) = 0xFFFF;\n\
                *(s32 *)(p2 + 0x310) = 0xFFFF;\n\
                p2 += 0x10;\n\
                i += 4;\n\
            } else {\n\
                break;\n\
            }\n\
        }\n\
        *(s32 *)(arg0 + 0x280) = 0xFFFF;\n\
    }\n\
    return arg0;\n\
}\n",
        );
        let res = variants(&src, &cs("func_80311A44"));
        assert_eq!(res.len(), 6, "expected 6 variants, got {}", res.len());

        let v0 = to_string(&res[0].1);
        assert!(v0.contains("for (i = 0; i < 27; i++)"), "v0:\n{v0}");
        assert!(
            v0.contains("*(s32 *)(arg0 + 0x304 + i * 4) = 0xFFFF;"),
            "v0:\n{v0}"
        );
        assert!(!v0.contains("u8 *p2;"), "v0 should drop unused p2:\n{v0}");

        let line = to_string(&res[1].1);
        assert!(
            line.contains("for (i = 0; i < 27; i++) { *(s32 *)(arg0 + 0x304 + i * 4) = 0xFFFF; }"),
            "one-line:\n{line}"
        );

        let v1 = to_string(&res[3].1);
        assert!(v1.contains("for (i = 0; i < 7; i++)"), "v1:\n{v1}");
        assert!(v1.contains("for (i = 0; i < 27; i++)"), "v1:\n{v1}");
        assert!(!v1.contains("u8 *p;"), "v1 should drop unused p:\n{v1}");

        let v2 = to_string(&res[4].1);
        assert!(v2.contains("extern void *func_802D3CB0(void *);"), "v2:\n{v2}");
        assert!(v2.contains("extern void *func_803172C4(void *);"), "v2:\n{v2}");

        let v3 = to_string(&res[5].1);
        assert!(v3.contains("extern \"C\""), "v3:\n{v3}");
        assert!(v3.contains("(u8 *)SystemHeap_Malloc(0x380)"), "v3:\n{v3}");
    }

    #[test]
    fn rerolls_straightline_unrolled_store_loop() {
        let src = cs(
            "void func_8030347C(void *arg0) {\n\
    s8 *temp_v1;\n\
\n\
    M2C_FIELD(arg0, s8 *, 0x48) = 0;\n\
    M2C_FIELD(arg0, s32 *, 0) = 0xFF;\n\
    M2C_FIELD(arg0, s32 *, 4) = 0xFF;\n\
    temp_v1 = (s8 *) arg0 + (2 * 4);\n\
    M2C_FIELD(temp_v1, s32 *, 0) = 0xFF;\n\
    M2C_FIELD(temp_v1, s32 *, 4) = 0xFF;\n\
    M2C_FIELD(temp_v1, s32 *, 8) = 0xFF;\n\
    M2C_FIELD(temp_v1, s32 *, 0xC) = 0xFF;\n\
}\n",
        );
        let res = variants(&src, &cs("func_8030347C"));
        assert_eq!(res.len(), 2, "expected 2 variants, got {}", res.len());

        let v0 = to_string(&res[0].1);
        assert!(v0.contains("s32 i;"), "v0:\n{v0}");
        assert!(!v0.contains("s8 *temp_v1;"), "v0 should replace unused temp_v1:\n{v0}");
        assert!(v0.contains("do {"), "v0:\n{v0}");
        assert!(v0.contains("*(s32 *)((u8 *)arg0 + i * 4) = 0xFF;"), "v0:\n{v0}");
        assert!(v0.contains("} while (i < 6);"), "v0:\n{v0}");

        let v1 = to_string(&res[1].1);
        assert!(v1.contains("for (i = 0; i < 6; i++)"), "v1:\n{v1}");
        assert!(v1.contains("*(s32 *)((u8 *)arg0 + i * 4) = 0xFF;"), "v1:\n{v1}");
    }

    #[test]
    fn ignores_non_uniform_unrolled_stores() {
        let src = cs(
            "void f(u8 *arg0) {\n\
    s32 i;\n\
    u8 *p;\n\
    i = 0;\n\
    p = arg0;\n\
    while (i != 8) {\n\
        *(s32 *)(p + 0x10) = 1;\n\
        *(s32 *)(p + 0x14) = 2;\n\
        p += 8;\n\
        i += 2;\n\
    }\n\
}\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
    #[test]
    fn rerolls_m2c_counter_first_prologue_inside_switch_case() {
        // IDO 5.3 -O2: a 10-word clear unrolled 4x with 2 peeled stores, as m2c writes it (the
        // counter set before the peeled stores, the loop inside a switch case). Only the one-line
        // `for` matched (305 -> 0 with the function's other fixes; 440 with the store on its own line).
        let src = cs(
            "s32 f(u8 *arg0, s32 mode) {\n\
    s32 var_a0;\n\
    u8 *var_v1;\n\
\n\
    switch (mode) {\n\
    case 13: /* mode 13 */\n\
        g();\n\
        var_a0 = 2;\n\
        M2C_FIELD(arg0, s32 *, 0x8B4) = 0;\n\
        M2C_FIELD(arg0, s32 *, 0x8B8) = 0;\n\
        var_v1 = arg0 + 8;\n\
        do {\n\
            var_a0 += 4;\n\
            M2C_FIELD(var_v1, s32 *, 0x8B4) = 0;\n\
            M2C_FIELD(var_v1, s32 *, 0x8B8) = 0;\n\
            M2C_FIELD(var_v1, s32 *, 0x8BC) = 0;\n\
            M2C_FIELD(var_v1, s32 *, 0x8C0) = 0;\n\
            var_v1 += 0x10;\n\
        } while (var_a0 != 0xA);\n\
        break;\n\
    }\n\
    return 0;\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        // (then the C++ form for `ido-7.1-ncc`, as for every reroll)
        assert_eq!(res.len(), 4, "expected 4 variants, got {}", res.len());
        assert!(to_string(&res[3].1).contains("extern \"C\""));
        assert!(to_string(&res[2].1).contains("u8 *var_v1;") && !to_string(&res[2].1).contains("var_v1 ="));
        assert!(res.iter().all(|(_, c)| to_string(c).contains("/* mode 13 */")), "the kept lines keep their comments");
        let multi = to_string(&res[0].1);
        assert!(multi.contains("for (var_a0 = 0; var_a0 < 10; var_a0++) {\n"), "{multi}");
        assert!(multi.contains("*(s32 *)(arg0 + 0x8B4 + var_a0 * 4) = 0;"), "{multi}");
        assert!(!multi.contains("var_v1"), "the pointer goes with its loop:\n{multi}");
        let line = to_string(&res[1].1);
        assert!(
            line.contains("for (var_a0 = 0; var_a0 < 10; var_a0++) { *(s32 *)(arg0 + 0x8B4 + var_a0 * 4) = 0; }"),
            "{line}"
        );
        assert!(line.contains("g();\nfor"), "the stores and assignments are replaced:\n{line}");
    }

    #[test]
    fn ignores_counter_first_prologue_with_wrong_count() {
        // The counter says 3 stores were peeled, but only two are there.
        let src = cs(
            "void f(u8 *arg0) {\n\
    s32 i;\n\
    u8 *p;\n\
    i = 3;\n\
    M2C_FIELD(arg0, s32 *, 0x10) = 0;\n\
    M2C_FIELD(arg0, s32 *, 0x14) = 0;\n\
    p = arg0 + 0xC;\n\
    do {\n\
        i += 4;\n\
        M2C_FIELD(p, s32 *, 0x10) = 0;\n\
        M2C_FIELD(p, s32 *, 0x14) = 0;\n\
        M2C_FIELD(p, s32 *, 0x18) = 0;\n\
        M2C_FIELD(p, s32 *, 0x1C) = 0;\n\
        p += 0x10;\n\
    } while (i != 0xB);\n\
}\n",
        );
        assert!(variants(&src, &cs("f")).is_empty());
    }
}
