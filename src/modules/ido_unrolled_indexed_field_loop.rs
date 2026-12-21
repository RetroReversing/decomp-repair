//! Rust-only repair: re-roll an IDO `-O2` peeled + 4x-unrolled indexed byte-store loop
//! through a pointer field back into a counted `for (i = 0; i < N; i++)` loop.
//!
//! Under IDO 7.1 `-O2`, a fixed-count byte-fill loop through a pointer field such as:
//! ```c
//! arg0->f28 = &D_80327054;
//! ...
//! for (i = 0; i < 13; i++) {
//!     arg0->f28[i] = 0;
//! }
//! ```
//! is peeled by `N % 4` iterations (using the already-materialized `&D_80327054` register
//! for `i = 0`, which `m2c` decompiles as `D_80327054 = 0;`) and unrolled 4x from `i = 1`
//! to `i = 13` (`0xD`). Re-compiling the unrolled `do { ... } while (var_v0 != 0xD);` form
//! loses the peeled store's register reuse and shifts register allocation across the setup
//! block (`aero-fighters-assaul` `func_802CA21C`: 510 -> 440 alone, 460 -> 85 after
//! `u8_field_store_readback_delta`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashMap;

const FAMILY: &str = "ido_unrolled_indexed_field_loop";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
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

fn looks_like_type_cast(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    t.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c.is_ascii_whitespace())
        && !t.chars().next().unwrap().is_ascii_digit()
}

fn strip_leading_casts(mut s: &str) -> &str {
    loop {
        let t = strip_outer_parens(s);
        if t.starts_with('(') {
            if let Some(close) = find_matching(t, 0, '(', ')') {
                let inside = t[1..close].trim();
                let after = t[close + 1..].trim();
                if !after.is_empty() && looks_like_type_cast(inside) {
                    s = after;
                    continue;
                }
            }
        }
        return t;
    }
}

fn parse_int(s: &str) -> Option<i64> {
    let s = strip_outer_parens(s.trim());
    if let Some(neg) = s.strip_prefix('-') {
        parse_int(neg).map(|v| -v)
    } else if let Some(pos) = s.strip_prefix('+') {
        parse_int(pos)
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        i64::from_str_radix(hex, 16).ok()
    } else {
        let dec = s.trim_end_matches(|c| matches!(c, 'u' | 'U' | 'l' | 'L'));
        dec.parse::<i64>().ok()
    }
}

fn normalize_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug)]
struct StmtSpan {
    start: usize, // byte offset within body_str
    end: usize,   // byte offset within body_str (exclusive)
    text: String,
}

fn split_top_level_stmt_spans(body: &str) -> Vec<StmtSpan> {
    let mut out = Vec::new();
    let bytes = body.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut start = 0usize;
    let mut paren = 0i32;
    let mut brace = 0i32;

    while i < len {
        let ch = bytes[i] as char;
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' => brace += 1,
            '}' => {
                brace -= 1;
                if brace == 0 && paren == 0 {
                    let piece = body[start..=i].trim();
                    if piece.starts_with("do")
                        && piece
                            .as_bytes()
                            .get(2)
                            .is_some_and(|&b| !b.is_ascii_alphanumeric() && b != b'_')
                    {
                        i += 1;
                        continue;
                    }
                    if !piece.is_empty() {
                        let trim_start = start + (body[start..=i].len() - body[start..=i].trim_start().len());
                        let trim_end = trim_start + piece.len();
                        out.push(StmtSpan {
                            start: trim_start,
                            end: trim_end,
                            text: piece.to_string(),
                        });
                    }
                    start = i + 1;
                }
            }
            ';' if paren == 0 && brace == 0 => {
                let piece = body[start..=i].trim();
                if !piece.is_empty() {
                    let trim_start = start + (body[start..=i].len() - body[start..=i].trim_start().len());
                    let trim_end = trim_start + piece.len();
                    out.push(StmtSpan {
                        start: trim_start,
                        end: trim_end,
                        text: piece.to_string(),
                    });
                }
                start = i + 1;
            }
            ':' if paren == 0 && brace == 0 => {
                let prefix = body[start..i].trim();
                if is_ident(prefix) {
                    let trim_start = start + (body[start..=i].len() - body[start..=i].trim_start().len());
                    out.push(StmtSpan {
                        start: trim_start,
                        end: i + 1,
                        text: format!("{prefix}:"),
                    });
                    start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim().strip_suffix(';')?;
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut eq_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b as char {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '=' if paren == 0 && bracket == 0 => {
                let prev = i.checked_sub(1).map(|k| bytes[k] as char);
                let next = bytes.get(i + 1).map(|&c| c as char);
                if next == Some('=')
                    || matches!(
                        prev,
                        Some('!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
                    )
                {
                    continue;
                }
                eq_idx = Some(i);
                break;
            }
            _ => {}
        }
    }
    let idx = eq_idx?;
    Some((s[..idx].trim(), s[idx + 1..].trim()))
}

fn is_byte_ptr_type(ty: &str) -> bool {
    let t = ty.trim();
    let Some(base) = t.strip_suffix('*') else {
        return false;
    };
    matches!(
        base.trim(),
        "u8" | "s8" | "char" | "unsigned char" | "signed char"
    )
}

/// Parse `idx` or `idx & 0xFFFFFFFFFFFFFFFF` (m2c 64-bit mask artifact) or `idx + K`.
fn parse_index_expr(expr: &str, idx_var: &str) -> Option<i64> {
    let s = strip_outer_parens(expr);
    if s == idx_var {
        return Some(0);
    }
    // `idx & 0xFFFFFFFFFFFFFFFF` (or any all-ones mask >= 0xFFFFFFFF)
    if let Some((lhs, rhs)) = s.split_once('&') {
        if strip_outer_parens(lhs) == idx_var {
            let rhs_t = strip_outer_parens(rhs);
            if rhs_t.eq_ignore_ascii_case("0xFFFFFFFFFFFFFFFF")
                || rhs_t.eq_ignore_ascii_case("0xFFFFFFFF")
            {
                return Some(0);
            }
        }
    }
    // `idx + K`
    if let Some((lhs, rhs)) = s.split_once('+') {
        if strip_outer_parens(lhs) == idx_var {
            return parse_int(rhs);
        }
    }
    None
}

/// Split `ptr_expr[index_expr]` into `(ptr_expr, index_expr)`.
fn split_subscript(expr: &str) -> Option<(&str, &str)> {
    let s = strip_outer_parens(expr);
    if !s.ends_with(']') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut open_idx = None;
    for i in (0..bytes.len()).rev() {
        match bytes[i] as char {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    open_idx = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let open = open_idx?;
    let base = s[..open].trim();
    let index = s[open + 1..s.len() - 1].trim();
    if base.is_empty() || index.is_empty() {
        return None;
    }
    Some((base, index))
}

/// Split `base + off` at top level (paren depth 0).
fn split_top_level_add(expr: &str) -> Option<(&str, i64)> {
    let s = strip_outer_parens(expr);
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut plus_pos = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b as char {
            '(' => paren += 1,
            ')' => paren -= 1,
            '[' => bracket += 1,
            ']' => bracket -= 1,
            '+' if paren == 0 && bracket == 0 && i > 0 => {
                plus_pos = Some(i);
            }
            _ => {}
        }
    }
    let pos = plus_pos?;
    let lhs = s[..pos].trim();
    let rhs = parse_int(&s[pos + 1..])?;
    Some((lhs, rhs))
}

/// Extract `(ptr_expr_raw, offset)` from an address expression that represents
/// `&ptr_expr[idx] + off` or `temp + off` (where `temp` aliases `&ptr_expr[idx]`).
fn parse_indexed_addr(
    addr: &str,
    idx_var: &str,
    temp_aliases: &HashMap<String, String>,
) -> Option<(String, i64)> {
    let s = strip_leading_casts(addr);
    if let Some((base_part, add_off)) = split_top_level_add(s) {
        let base_inner = strip_leading_casts(base_part);
        if let Some(sub_expr) = base_inner.strip_prefix('&') {
            let (ptr_expr, index_expr) = split_subscript(sub_expr)?;
            let sub_off = parse_index_expr(index_expr, idx_var)?;
            return Some((ptr_expr.to_string(), sub_off + add_off));
        }
        if is_ident(base_inner) {
            if let Some(ptr_expr) = temp_aliases.get(base_inner) {
                return Some((ptr_expr.clone(), add_off));
            }
        }
    } else if let Some(sub_expr) = s.strip_prefix('&') {
        let (ptr_expr, index_expr) = split_subscript(sub_expr)?;
        let sub_off = parse_index_expr(index_expr, idx_var)?;
        return Some((ptr_expr.to_string(), sub_off));
    } else if is_ident(s) {
        if let Some(ptr_expr) = temp_aliases.get(s) {
            return Some((ptr_expr.clone(), 0));
        }
    }
    None
}

/// Parse a byte store inside the unrolled loop body into `(ptr_expr_raw, offset, value_str, value_int)`.
fn parse_loop_byte_store(
    stmt: &str,
    idx_var: &str,
    temp_aliases: &HashMap<String, String>,
) -> Option<(String, i64, String, i64)> {
    let (lhs, rhs) = parse_simple_assign(stmt)?;
    let val_int = parse_int(rhs)?;
    let lhs_s = strip_outer_parens(lhs);

    // Form 1: `ptr_expr[idx]` or `ptr_expr[idx + off]`
    if let Some((ptr_expr, index_expr)) = split_subscript(lhs_s) {
        if let Some(off) = parse_index_expr(index_expr, idx_var) {
            return Some((ptr_expr.to_string(), off, rhs.trim().to_string(), val_int));
        }
    }

    // Form 2: `M2C_FIELD(addr, s8|u8 *, off)`
    if let Some(rest) = lhs_s.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if rest.starts_with('(') && rest.ends_with(')') {
            let inner = &rest[1..rest.len() - 1];
            // Split at top-level commas (paren/bracket depth 0).
            let mut parts = Vec::new();
            let mut p = 0i32;
            let mut b = 0i32;
            let mut last = 0usize;
            for (i, ch) in inner.char_indices() {
                match ch {
                    '(' => p += 1,
                    ')' => p -= 1,
                    '[' => b += 1,
                    ']' => b -= 1,
                    ',' if p == 0 && b == 0 => {
                        parts.push(inner[last..i].trim());
                        last = i + 1;
                    }
                    _ => {}
                }
            }
            parts.push(inner[last..].trim());
            if parts.len() == 3 && is_byte_ptr_type(parts[1]) {
                let off = parse_int(parts[2])?;
                let (ptr_expr, base_off) = parse_indexed_addr(parts[0], idx_var, temp_aliases)?;
                return Some((ptr_expr, base_off + off, rhs.trim().to_string(), val_int));
            }
        }
    }

    // Form 3: `*((u8|s8 *) (addr))`
    if let Some(deref) = lhs_s.strip_prefix('*') {
        let deref = strip_outer_parens(deref);
        if deref.starts_with('(') {
            let close = find_matching(deref, 0, '(', ')')?;
            let ty = deref[1..close].trim();
            if is_byte_ptr_type(ty) {
                let addr = &deref[close + 1..];
                let (ptr_expr, off) = parse_indexed_addr(addr, idx_var, temp_aliases)?;
                return Some((ptr_expr, off, rhs.trim().to_string(), val_int));
            }
        }
    }

    None
}

fn parse_step_by_4(stmt: &str, idx_var: &str) -> bool {
    let Some(s) = stmt.trim().strip_suffix(';') else {
        return false;
    };
    let s = s.trim();
    if let Some((lhs, rhs)) = s.split_once("+=") {
        if lhs.trim() == idx_var && parse_int(rhs) == Some(4) {
            return true;
        }
    }
    if let Some((lhs, rhs)) = parse_simple_assign(stmt) {
        if lhs == idx_var {
            if let Some((a, b)) = rhs.split_once('+') {
                if a.trim() == idx_var && parse_int(b) == Some(4) {
                    return true;
                }
            }
        }
    }
    false
}

/// Parse `do { ... } while (idx != N);` and return `(idx_var, bound_raw, bound_int, inner_stmts)`.
fn parse_do_while_ne(stmt: &str) -> Option<(String, String, i64, Vec<StmtSpan>)> {
    let s = stmt.trim();
    let rest = s.strip_prefix("do")?;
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
    let inner = &rest[1..close_b];
    let after = rest[close_b + 1..].trim();
    let w = after.strip_prefix("while")?.trim_start().trim_end_matches(';').trim();
    let cond = strip_outer_parens(w);
    let (lhs, rhs) = cond.split_once("!=")?;
    let lhs = strip_outer_parens(lhs);
    let rhs = strip_outer_parens(rhs);
    let (idx_var, bound_raw, bound_int) = if is_ident(lhs) {
        (lhs.to_string(), rhs.to_string(), parse_int(rhs)?)
    } else if is_ident(rhs) {
        (rhs.to_string(), lhs.to_string(), parse_int(lhs)?)
    } else {
        return None;
    };
    Some((
        idx_var,
        bound_raw,
        bound_int,
        split_top_level_stmt_spans(inner),
    ))
}

/// Normalize a pointer field expression for comparison (strip outer parens + collapse whitespace).
fn norm_ptr_expr(expr: &str) -> String {
    normalize_ws(strip_outer_parens(expr))
}

fn byte_to_char_offset(s: &str, byte_off: usize) -> usize {
    s[..byte_off].chars().count()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body_start_char = part.opening + 1;
    let body_str: String = source[body_start_char..part.end].iter().collect();
    let stmts = split_top_level_stmt_spans(&body_str);
    if stmts.len() < 2 {
        return vec![];
    }

    // Track pointer-field stores `ptr_expr = &SYM;` (or `ptr_expr = SYM;`) seen before the loop.
    let mut ptr_to_sym: HashMap<String, String> = HashMap::new();
    let mut out: Vec<(Text, Text)> = Vec::new();

    for (loop_idx, stmt) in stmts.iter().enumerate() {
        if let Some((lhs, rhs)) = parse_simple_assign(&stmt.text) {
            let rhs_s = strip_leading_casts(rhs);
            let sym = rhs_s.strip_prefix('&').map(str::trim).unwrap_or(rhs_s);
            if is_ident(sym) {
                ptr_to_sym.insert(norm_ptr_expr(lhs), sym.to_string());
            }
        }

        let Some((idx_var, bound_raw, bound_int, inner_stmts)) = parse_do_while_ne(&stmt.text)
        else {
            continue;
        };
        if bound_int < 4 || bound_int > 4096 || loop_idx == 0 {
            continue;
        }

        // Check immediately preceding `idx_var = R;` with `R` in 0..=3 and `(bound_int - R) % 4 == 0`.
        let init_idx = loop_idx - 1;
        let Some((init_lhs, init_rhs)) = parse_simple_assign(&stmts[init_idx].text) else {
            continue;
        };
        if init_lhs != idx_var {
            continue;
        }
        let Some(rem) = parse_int(init_rhs) else {
            continue;
        };
        if !(0..=3).contains(&rem) || bound_int <= rem || (bound_int - rem) % 4 != 0 {
            continue;
        }

        // Parse the 4 stores, optional temp alias, and `idx += 4;` inside the do-while body.
        let mut temp_aliases: HashMap<String, String> = HashMap::new();
        let mut stepped = 0usize;
        let mut stores: Vec<(String, i64, String, i64)> = Vec::new();
        let mut valid_body = true;

        for inner in &inner_stmts {
            if parse_step_by_4(&inner.text, &idx_var) {
                stepped += 1;
                continue;
            }
            if let Some(st) = parse_loop_byte_store(&inner.text, &idx_var, &temp_aliases) {
                stores.push(st);
                continue;
            }
            // Check `temp = &ptr_expr[idx];`
            if let Some((lhs, rhs)) = parse_simple_assign(&inner.text) {
                if is_ident(lhs) {
                    if let Some((ptr_expr, 0)) = parse_indexed_addr(rhs, &idx_var, &temp_aliases) {
                        temp_aliases.insert(lhs.to_string(), ptr_expr);
                        continue;
                    }
                }
            }
            valid_body = false;
            break;
        }

        if !valid_body || stepped != 1 || stores.len() != 4 {
            continue;
        }

        // All 4 stores must target the same pointer expression, same constant value, and offsets {0, 1, 2, 3}.
        let canonical_ptr_raw = stores[0].0.clone();
        let canonical_ptr_norm = norm_ptr_expr(&canonical_ptr_raw);
        let fill_val_raw = stores[0].2.clone();
        let fill_val_int = stores[0].3;

        let mut seen_off = [false; 4];
        let mut all_match = true;
        for (p, off, _, v) in &stores {
            if norm_ptr_expr(p) != canonical_ptr_norm || *v != fill_val_int {
                all_match = false;
                break;
            }
            if (0..=3).contains(off) {
                seen_off[*off as usize] = true;
            } else {
                all_match = false;
                break;
            }
        }
        if !all_match || seen_off != [true, true, true, true] {
            continue;
        }

        // Match `rem` peeled prologue stores immediately before `init_idx`.
        let rem_usize = rem as usize;
        if init_idx < rem_usize {
            continue;
        }
        let peeled_start_idx = init_idx - rem_usize;
        let known_sym = ptr_to_sym.get(&canonical_ptr_norm).map(String::as_str);

        let mut peeled_ok = true;
        for k in 0..rem_usize {
            let p_stmt = &stmts[peeled_start_idx + k].text;
            let Some((p_lhs, p_rhs)) = parse_simple_assign(p_stmt) else {
                peeled_ok = false;
                break;
            };
            if parse_int(p_rhs) != Some(fill_val_int) {
                peeled_ok = false;
                break;
            }
            let p_lhs_s = strip_outer_parens(p_lhs);
            let matches_sym = k == 0 && known_sym.is_some_and(|sym| p_lhs_s == sym);
            let matches_sym_sub = known_sym.is_some_and(|sym| {
                split_subscript(p_lhs_s)
                    .is_some_and(|(b, idx)| b == sym && parse_int(idx) == Some(k as i64))
            });
            let matches_ptr_sub = split_subscript(p_lhs_s).is_some_and(|(b, idx)| {
                norm_ptr_expr(b) == canonical_ptr_norm && parse_int(idx) == Some(k as i64)
            });
            if !matches_sym && !matches_sym_sub && !matches_ptr_sub {
                peeled_ok = false;
                break;
            }
        }
        if !peeled_ok {
            continue;
        }

        // Determine indentation of the first replaced statement.
        let replace_start_byte = stmts[peeled_start_idx].start;
        let replace_end_byte = stmt.end;
        let line_start = body_str[..replace_start_byte]
            .rfind('\n')
            .map(|p| p + 1)
            .unwrap_or(0);
        let indent = &body_str[line_start..replace_start_byte];
        let indent_str = if indent.chars().all(|c| c == ' ' || c == '\t') {
            indent
        } else {
            "  "
        };

        let replacement = format!(
            "for ({idx_var} = 0; {idx_var} < {bound_raw}; {idx_var}++)\n{indent_str}{{\n{indent_str}  {canonical_ptr_raw}[{idx_var}] = {fill_val_raw};\n{indent_str}}}"
        );

        let start_char = body_start_char + byte_to_char_offset(&body_str, replace_start_byte);
        let end_char = body_start_char + byte_to_char_offset(&body_str, replace_end_byte);
        let child = edit(source, &[(start_char, end_char, cs(&replacement))]);
        if child != source && !out.iter().any(|(_, t)| t == &child) {
            out.push((cs(FAMILY), child));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_indexed_field_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    #[test]
    fn rerolls_peeled_raw_cast_indexed_field_loop() {
        let src = concat!(
            "extern s8 D_80327054;\n",
            "void func_802CA21C(void *arg0)\n",
            "{\n",
            "  s32 var_v0;\n",
            "  s8 *temp_t1;\n",
            "  *((s8 **) (((char *) arg0) + 0x28)) = &D_80327054;\n",
            "  D_80327054 = 0;\n",
            "  var_v0 = 1;\n",
            "  do\n",
            "  {\n",
            "    (*((s8 **) (((char *) arg0) + 0x28)))[var_v0] = 0;\n",
            "    *((u8 *) (((char *) (&(*((s8 **) (((char *) arg0) + 0x28)))[var_v0 & 0xFFFFFFFFFFFFFFFF])) + 1)) = 0;\n",
            "    *((u8 *) (((char *) (&(*((s8 **) (((char *) arg0) + 0x28)))[var_v0])) + 2)) = 0;\n",
            "    temp_t1 = &(*((s8 **) (((char *) arg0) + 0x28)))[var_v0];\n",
            "    var_v0 += 4;\n",
            "    *((u8 *) (((char *) temp_t1) + 3)) = 0;\n",
            "  }\n",
            "  while (var_v0 != 0xD);\n",
            "}\n",
        );
        let out = run(src, "func_802CA21C");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (var_v0 = 0; var_v0 < 0xD; var_v0++)"));
        assert!(out[0].contains("(*((s8 **) (((char *) arg0) + 0x28)))[var_v0] = 0;"));
        assert!(!out[0].contains("D_80327054 = 0;"));
        assert!(!out[0].contains("while (var_v0 != 0xD)"));
    }

    #[test]
    fn rerolls_peeled_m2c_field_indexed_loop() {
        let src = concat!(
            "extern s8 D_80327054;\n",
            "void func_802CA21C(void *arg0) {\n",
            "    s32 var_v0;\n",
            "    s8 *temp_t1;\n",
            "    M2C_FIELD(arg0, s8 **, 0x28) = &D_80327054;\n",
            "    D_80327054 = 0;\n",
            "    var_v0 = 1;\n",
            "    do {\n",
            "        M2C_FIELD(arg0, s8 **, 0x28)[var_v0] = 0;\n",
            "        M2C_FIELD(&M2C_FIELD(arg0, s8 **, 0x28)[var_v0], s8 *, 1) = 0;\n",
            "        M2C_FIELD(&M2C_FIELD(arg0, s8 **, 0x28)[var_v0], s8 *, 2) = 0;\n",
            "        temp_t1 = &M2C_FIELD(arg0, s8 **, 0x28)[var_v0];\n",
            "        var_v0 += 4;\n",
            "        M2C_FIELD(temp_t1, s8 *, 3) = 0;\n",
            "    } while (var_v0 != 0xD);\n",
            "}\n",
        );
        let out = run(src, "func_802CA21C");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("for (var_v0 = 0; var_v0 < 0xD; var_v0++)"));
        assert!(out[0].contains("M2C_FIELD(arg0, s8 **, 0x28)[var_v0] = 0;"));
        assert!(!out[0].contains("D_80327054 = 0;"));
    }

    #[test]
    fn declines_mismatched_fill_values_or_non_matching_peel() {
        let mismatch = concat!(
            "extern s8 D_80327054;\n",
            "void f(void *arg0) {\n",
            "    s32 i;\n",
            "    M2C_FIELD(arg0, s8 **, 0x28) = &D_80327054;\n",
            "    D_80327054 = 1;\n",
            "    i = 1;\n",
            "    do {\n",
            "        M2C_FIELD(arg0, s8 **, 0x28)[i] = 0;\n",
            "        M2C_FIELD(&M2C_FIELD(arg0, s8 **, 0x28)[i], s8 *, 1) = 0;\n",
            "        M2C_FIELD(&M2C_FIELD(arg0, s8 **, 0x28)[i], s8 *, 2) = 0;\n",
            "        M2C_FIELD(&M2C_FIELD(arg0, s8 **, 0x28)[i], s8 *, 3) = 0;\n",
            "        i += 4;\n",
            "    } while (i != 0xD);\n",
            "}\n",
        );
        assert!(run(mismatch, "f").is_empty());
    }
}
