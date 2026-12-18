//! Rust-only repair: re-roll an IDO `-O2` 4x-unrolled byte-array constant-fill loop
//! (over 1 or more global arrays) whose pointer cursor compares against an end address
//! (often the adjacent global symbol in BSS/data) back into a counted `for (i = 0; i < N; i++)`
//! loop.
//!
//! Under IDO 7.1 `-O2`, a fixed-count byte-fill loop such as:
//! ```c
//! for (i = 0; i < 16; i++) {
//!     gActiveEmitterIds[i] = 0xFF;
//!     gVoiceSlotEmitterMap[i] = 0xFF;
//! }
//! ```
//! is unrolled 4x with induction-variable elimination: IDO replaces `i` with pointer
//! cursors stepped by 4 bytes per iteration and compares one cursor against
//! `gVoiceSlotEmitterMap + 16`, which in BSS aliases `&gActiveEmitterCount`. `m2c`
//! decompiles that as a `do { ... } while (var_v1 != &gActiveEmitterCount);` (or
//! `goto` loop) with four byte stores per cursor. Compiling the pointer-compare form
//! back under IDO `-O2` inserts a trip-count modulo-4 guard (`subu`/`andi 0xf`) because
//! IDO cannot prove the distance between two distinct extern symbols is a multiple of 4
//! (stalling at score 160 on `func_802021EC` in `aero-fighters-assaul`), whereas
//! re-rolling into the counted `for` loop matches at score 0.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::{HashMap, HashSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_unrolled_byte_fill_loop",
    families: &["ido_unrolled_byte_fill_loop"],
    needs: &["source", "name", "header"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_unrolled_byte_fill_loop";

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
    let is_id_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i + nb.len() <= bytes.len() {
        if &bytes[i..i + nb.len()] == nb {
            let left_ok = i == 0 || !is_id_byte(bytes[i - 1]);
            let right_ok = i + nb.len() == bytes.len() || !is_id_byte(bytes[i + nb.len()]);
            if left_ok && right_ok {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn parse_int(s: &str) -> Option<i64> {
    let s = strip_outer_parens(s.trim());
    if let Some(neg) = s.strip_prefix('-') {
        parse_int(neg).map(|v| -v)
    } else if let Some(pos) = s.strip_prefix('+') {
        parse_int(pos)
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        let hex = hex.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
        i64::from_str_radix(hex, 16).ok()
    } else {
        let dec = s.trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
        dec.parse::<i64>().ok()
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

/// Strip leading C-style casts like `(int)`, `(s32 *)`, `(u8 *)`, `(void *)`.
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

fn looks_like_type_cast(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    t.chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c.is_ascii_whitespace())
        && !t.chars().next().unwrap().is_ascii_digit()
}

/// Split a C block body into top-level statements (including labels attached to
/// their following statement or standalone `label:` items).
fn split_top_level_stmts(body: &str) -> Vec<String> {
    let mut stmts = Vec::new();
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
                    // Check if this is `do { ... } while (...);`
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
                        stmts.push(piece.to_string());
                    }
                    start = i + 1;
                }
            }
            ';' if paren == 0 && brace == 0 => {
                let piece = body[start..=i].trim();
                if !piece.is_empty() {
                    stmts.push(piece.to_string());
                }
                start = i + 1;
            }
            ':' if paren == 0 && brace == 0 => {
                let prefix = body[start..i].trim();
                if is_ident(prefix) {
                    stmts.push(format!("{prefix}:"));
                    start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let tail = body[start..].trim();
    if !tail.is_empty() {
        stmts.push(tail.to_string());
    }
    stmts
}

fn is_noop_stmt(stmt: &str) -> bool {
    let s = stmt.trim();
    if s == ";" || s == "{}" || s == "{ }" {
        return true;
    }
    // `if (0) { }` or `if (0) {}`
    if let Some(rest) = s.strip_prefix("if") {
        let rest = rest.trim_start();
        if let Some(close) = rest.starts_with('(').then(|| find_matching(rest, 0, '(', ')')).flatten() {
            let cond = strip_outer_parens(&rest[1..close]);
            let after = rest[close + 1..].trim();
            if cond == "0" && (after == "{}" || after == "{ }" || after == ";") {
                return true;
            }
        }
    }
    // `do { } while (0);` or `do { } while (0 != 0U);`
    if let Some(rest) = s.strip_prefix("do") {
        if rest.chars().next().is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_') {
            let rest = rest.trim_start();
            if let Some(close_b) = rest.starts_with('{').then(|| find_matching(rest, 0, '{', '}')).flatten() {
                let inner = rest[1..close_b].trim();
                let after = rest[close_b + 1..].trim();
                if inner.is_empty() {
                    if let Some(w) = after.strip_prefix("while") {
                        let w = w.trim_start().trim_end_matches(';').trim();
                        let cond = strip_outer_parens(w);
                        if cond == "0" || cond == "0 != 0U" || cond == "0 != 0" {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

#[derive(Clone, Debug)]
struct LocalDecl {
    name: String,
    init_val: Option<String>,
    raw: String,
}

/// Try to parse a simple local variable declaration such as:
/// - `s32 *var_a0;`
/// - `int __repair_constant = 0xFF;`
/// - `M2C_UNK *var_v1;`
fn parse_local_decl(stmt: &str) -> Option<LocalDecl> {
    let s = stmt.trim().strip_suffix(';')?;
    if s.contains('(') || s.contains('{') || s.contains(',') {
        return None;
    }
    // Reject statements starting with control keywords or return.
    let first_word = s.split_whitespace().next()?;
    if matches!(
        first_word,
        "return" | "goto" | "if" | "for" | "while" | "do" | "switch" | "else" | "break" | "continue"
    ) {
        return None;
    }
    let (lhs, init_val) = if let Some((l, r)) = s.split_once('=') {
        if r.starts_with('=') {
            return None;
        }
        (l.trim(), Some(r.trim().to_string()))
    } else {
        (s, None)
    };
    // Must have at least a type token before the variable name.
    let name_start = lhs
        .rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .map(|i| i + 1)
        .unwrap_or(0);
    let name = lhs[name_start..].trim();
    let ty = lhs[..name_start].trim();
    if ty.is_empty() || !is_ident(name) {
        return None;
    }
    // Reject assignments like `*p = 0` or `a = 1`.
    if ty.ends_with('+') || ty.ends_with('-') || ty.ends_with('&') || ty.ends_with('|') {
        return None;
    }
    if !ty
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '*' || c.is_ascii_whitespace())
    {
        return None;
    }
    Some(LocalDecl {
        name: name.to_string(),
        init_val,
        raw: stmt.trim().to_string(),
    })
}

/// Parse a simple assignment `lhs = rhs;` (not `==`, `+=`, etc.).
fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim().strip_suffix(';')?;
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut eq_idx = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b as char {
            '(' => paren += 1,
            ')' => paren -= 1,
            '=' if paren == 0 => {
                let prev = i.checked_sub(1).map(|k| bytes[k] as char);
                let next = bytes.get(i + 1).map(|&c| c as char);
                if next == Some('=')
                    || matches!(prev, Some('!' | '<' | '>' | '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^'))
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

/// Parse a cursor step: `p += 4;`, `p = p + 4;`, `p++;`, `++p;`.
fn parse_cursor_step(stmt: &str) -> Option<String> {
    let s = stmt.trim().strip_suffix(';')?.trim();
    if let Some(p) = s.strip_suffix("++") {
        let p = p.trim();
        if is_ident(p) {
            return Some(p.to_string());
        }
    }
    if let Some(p) = s.strip_prefix("++") {
        let p = p.trim();
        if is_ident(p) {
            return Some(p.to_string());
        }
    }
    if let Some((lhs, rhs)) = s.split_once("+=") {
        let p = lhs.trim();
        if is_ident(p) && parse_int(rhs) == Some(4) {
            return Some(p.to_string());
        }
    }
    if let Some((lhs, rhs)) = parse_simple_assign(stmt) {
        if is_ident(lhs) {
            if let Some((a, b)) = rhs.split_once('+') {
                if a.trim() == lhs && parse_int(b) == Some(4) {
                    return Some(lhs.to_string());
                }
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
struct ByteStore {
    cursor: String,
    offset: i64,
    value_expr: String,
    is_unsigned: bool,
}

fn is_byte_ptr_type(ty: &str) -> Option<bool> {
    let t = ty.trim();
    let base = t.strip_suffix('*')?.trim();
    match base {
        "u8" | "unsigned char" => Some(true),
        "s8" | "char" | "signed char" => Some(false),
        _ => None,
    }
}

/// Parse a byte store through a cursor:
/// - `M2C_FIELD(p, s8 *, off) = val;`
/// - `*((u8 *) (((char *) p) + off)) = val;`
/// - `*(s8 *)((u8 *)p + off) = val;`
fn parse_byte_store(stmt: &str) -> Option<ByteStore> {
    let (lhs, rhs) = parse_simple_assign(stmt)?;
    let lhs = strip_outer_parens(lhs);
    // Form 1: M2C_FIELD(ptr, s8 *, off)
    if let Some(rest) = lhs.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if rest.starts_with('(') && rest.ends_with(')') {
            let inner = &rest[1..rest.len() - 1];
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() == 3 {
                let ptr = strip_outer_parens(parts[0]);
                let is_unsigned = is_byte_ptr_type(parts[1])?;
                let off = parse_int(parts[2])?;
                if is_ident(ptr) {
                    return Some(ByteStore {
                        cursor: ptr.to_string(),
                        offset: off,
                        value_expr: rhs.trim().to_string(),
                        is_unsigned,
                    });
                }
            }
        }
    }
    // Form 2: *((u8 *) (((char *) p) + off)) or *(s8 *)((u8 *)p + off)
    if let Some(deref) = lhs.strip_prefix('*') {
        let deref = strip_outer_parens(deref);
        if deref.starts_with('(') {
            let close = find_matching(deref, 0, '(', ')')?;
            let ty = deref[1..close].trim();
            let is_unsigned = is_byte_ptr_type(ty)?;
            let addr = strip_outer_parens(&deref[close + 1..]);
            if let Some((cursor, offset)) = parse_ptr_plus_offset(addr) {
                return Some(ByteStore {
                    cursor,
                    offset,
                    value_expr: rhs.trim().to_string(),
                    is_unsigned,
                });
            }
        }
    }
    None
}

/// Parse `((char *) p) + off` or `((char *) p) - off` or `(u8 *)p + off` into `(p, offset)`.
fn parse_ptr_plus_offset(addr: &str) -> Option<(String, i64)> {
    let s = strip_outer_parens(addr);
    let bytes = s.as_bytes();
    let mut paren = 0i32;
    let mut op_pos = None;
    let mut op_char = '+';
    for (i, &b) in bytes.iter().enumerate() {
        match b as char {
            '(' => paren += 1,
            ')' => paren -= 1,
            '+' | '-' if paren == 0 && i > 0 => {
                op_pos = Some(i);
                op_char = b as char;
            }
            _ => {}
        }
    }
    let pos = op_pos?;
    let base_raw = strip_leading_casts(&s[..pos]);
    let off_raw = &s[pos + 1..];
    if !is_ident(base_raw) {
        return None;
    }
    let off = parse_int(off_raw)?;
    let signed_off = if op_char == '-' { -off } else { off };
    Some((base_raw.to_string(), signed_off))
}

/// Extract `(base_expr, sym_name)` from a cursor initializer RHS like:
/// `&gActiveEmitterIds`, `gActiveEmitterIds`, `(int) gVoiceSlotEmitterMap`.
fn parse_symbol_base(rhs: &str) -> Option<(String, String)> {
    let stripped = strip_leading_casts(rhs);
    if let Some(sym) = stripped.strip_prefix('&') {
        let sym = sym.trim();
        if is_ident(sym) {
            return Some((format!("&{sym}"), sym.to_string()));
        }
    } else if is_ident(stripped) {
        return Some((stripped.to_string(), stripped.to_string()));
    }
    None
}

/// Parse a `ptr != end` condition into `(ptr, end)`.
fn parse_ne_cond(cond: &str) -> Option<(String, String)> {
    let s = strip_outer_parens(cond);
    let (lhs, rhs) = s.split_once("!=")?;
    let lhs = strip_leading_casts(lhs);
    let rhs = strip_leading_casts(rhs);
    if is_ident(lhs) {
        return Some((lhs.to_string(), rhs.to_string()));
    }
    if is_ident(rhs) {
        return Some((rhs.to_string(), lhs.to_string()));
    }
    None
}

/// Try to extract a hex address from a `D_XXXXXXXX` symbol name.
fn parse_symbol_addr(sym: &str) -> Option<u64> {
    let hex = sym.strip_prefix("D_").or_else(|| sym.strip_prefix("g_"))?;
    if hex.len() == 8 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        None
    }
}

/// Check if `text` declares `extern <ty> <sym>[<N>];` and return `N`.
fn find_array_size_in_decls(text: &str, sym: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let sb = sym.as_bytes();
    let is_id = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    while i + sb.len() < bytes.len() {
        if &bytes[i..i + sb.len()] == sb {
            let left_ok = i == 0 || !is_id(bytes[i - 1]);
            let right_pos = i + sb.len();
            let right_ok = right_pos == bytes.len() || !is_id(bytes[right_pos]);
            if left_ok && right_ok {
                let after = text[right_pos..].trim_start();
                if let Some(rest) = after.strip_prefix('[') {
                    if let Some(close) = rest.find(']') {
                        if let Some(n) = parse_int(&rest[..close]) {
                            if n >= 4 && n % 4 == 0 && n <= 4096 {
                                return Some(n);
                            }
                        }
                    }
                }
            }
        }
        i += 1;
    }
    None
}

struct LoopMatch {
    /// Index in `stmts` of the first statement of the loop structure.
    loop_start: usize,
    /// Index in `stmts` (exclusive) after the loop structure.
    loop_end: usize,
    /// Statements inside the loop body.
    body_stmts: Vec<String>,
    /// The cursor variable tested in `ptr != end`.
    bound_cursor: String,
    /// The end expression in `ptr != end` (stripped of casts).
    bound_end: String,
    /// If an assignment `end_var = end_sym;` sat between the loop body and `if (ptr != end_var)`.
    trailing_end_assign: Option<(String, String)>,
}

fn find_unrolled_loop(stmts: &[String]) -> Option<LoopMatch> {
    // Form A: `do { ... } while (ptr != end);`
    for (idx, stmt) in stmts.iter().enumerate() {
        let s = stmt.trim();
        if let Some(rest) = s.strip_prefix("do") {
            if rest
                .chars()
                .next()
                .is_some_and(|c| !c.is_ascii_alphanumeric() && c != '_')
            {
                let rest = rest.trim_start();
                if let Some(close_b) = rest.starts_with('{').then(|| find_matching(rest, 0, '{', '}')).flatten() {
                    let inner = &rest[1..close_b];
                    let after = rest[close_b + 1..].trim();
                    if let Some(w) = after.strip_prefix("while") {
                        let w = w.trim_start().trim_end_matches(';').trim();
                        if let Some((ptr, end)) = parse_ne_cond(w) {
                            return Some(LoopMatch {
                                loop_start: idx,
                                loop_end: idx + 1,
                                body_stmts: split_top_level_stmts(inner),
                                bound_cursor: ptr,
                                bound_end: end,
                                trailing_end_assign: None,
                            });
                        }
                    }
                }
            }
        }
    }

    // Form B: `label:` followed by `{ ... }` (or flat statements), optional `end_var = end_sym;`,
    // and `if (ptr != end) { [noop;] goto label; }`
    for (idx, stmt) in stmts.iter().enumerate() {
        let Some(label) = stmt.trim().strip_suffix(':') else {
            continue;
        };
        if !is_ident(label) {
            continue;
        }
        // Look ahead for `if (ptr != end) { ... goto label; }`
        for j in (idx + 1)..stmts.len() {
            let s = stmts[j].trim();
            let Some(rest) = s.strip_prefix("if") else {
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
            let Some(close_p) = rest.starts_with('(').then(|| find_matching(rest, 0, '(', ')')).flatten() else {
                continue;
            };
            let cond = &rest[1..close_p];
            let Some((ptr, end)) = parse_ne_cond(cond) else {
                continue;
            };
            let then_part = rest[close_p + 1..].trim();
            let then_inner = if let Some(inner) = then_part.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
                inner.trim()
            } else {
                then_part
            };
            let then_stmts: Vec<String> = split_top_level_stmts(then_inner)
                .into_iter()
                .filter(|t| !is_noop_stmt(t))
                .collect();
            if then_stmts.len() != 1 {
                continue;
            }
            let expected_goto = format!("goto {label};");
            if then_stmts[0].trim() != expected_goto {
                continue;
            }
            // Collect body statements between `idx + 1` and `j`, checking for an optional
            // `end_var = end_sym;` right before `j`.
            let mut body_end = j;
            let mut trailing_end_assign = None;
            if body_end > idx + 1 && is_ident(&end) {
                if let Some((lhs, rhs)) = parse_simple_assign(&stmts[body_end - 1]) {
                    if lhs == end {
                        trailing_end_assign = Some((lhs.to_string(), rhs.to_string()));
                        body_end -= 1;
                    }
                }
            }
            let mut body_stmts = Vec::new();
            for item in &stmts[idx + 1..body_end] {
                let t = item.trim();
                if t.starts_with('{') && t.ends_with('}') {
                    body_stmts.extend(split_top_level_stmts(&t[1..t.len() - 1]));
                } else {
                    body_stmts.push(t.to_string());
                }
            }
            return Some(LoopMatch {
                loop_start: idx,
                loop_end: j + 1,
                body_stmts,
                bound_cursor: ptr,
                bound_end: end,
                trailing_end_assign,
            });
        }
    }

    None
}

/// Find any non-array `extern <ty> <sym>;` declaration before `limit` in `source_str`
/// and return `(char_start, char_end, replacement)` to retype it as `extern u8 <sym>[];`
/// so direct `sym[i]` indexing compiles without a pointer cast (a cast inhibits IDO's
/// induction-variable elimination).
fn find_scalar_extern_edits(
    source_str: &str,
    limit_chars: usize,
    syms: &[String],
) -> Vec<(usize, usize, Vec<char>)> {
    let prefix: String = source_str.chars().take(limit_chars).collect();
    let mut edits = Vec::new();
    let mut char_offset = 0usize;
    for line in prefix.split_inclusive('\n') {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("extern") {
            if rest.chars().next().is_some_and(|c| c.is_ascii_whitespace()) {
                if let Some(semi) = trimmed.find(';') {
                    let decl = trimmed[..semi].trim();
                    if !decl.contains('[') && !decl.contains('(') {
                        for sym in syms {
                            if let Some(before_sym) = decl.strip_suffix(sym.as_str()) {
                                if before_sym
                                    .chars()
                                    .last()
                                    .is_some_and(|c| c.is_ascii_whitespace() || c == '*')
                                {
                                    let line_chars = line.chars().count();
                                    let trailing_nl = if line.ends_with('\n') { "\n" } else { "" };
                                    edits.push((
                                        char_offset,
                                        char_offset + line_chars,
                                        cs(&format!("extern u8 {sym}[];{trailing_nl}")),
                                    ));
                                    break;
                                }
                            }
                        }
                    }
                }
            }
        }
        char_offset += line.chars().count();
    }
    edits
}

struct RerollOutput {
    bodies: Vec<String>,
    array_syms: Vec<String>,
}

fn try_reroll(source_str: &str, body_str: &str, header_str: &str) -> Option<RerollOutput> {
    let stmts = split_top_level_stmts(body_str);
    if stmts.is_empty() {
        return None;
    }

    // Parse leading local declarations.
    let mut decl_end = 0usize;
    let mut decls = Vec::new();
    let mut const_locals: HashMap<String, String> = HashMap::new();
    while decl_end < stmts.len() {
        if let Some(d) = parse_local_decl(&stmts[decl_end]) {
            if let Some(ref init) = d.init_val {
                if parse_int(init).is_some() {
                    const_locals.insert(d.name.clone(), init.clone());
                }
            }
            decls.push(d);
            decl_end += 1;
        } else {
            break;
        }
    }

    let lp = find_unrolled_loop(&stmts)?;
    if lp.loop_start < decl_end {
        return None;
    }

    // Also record any constant local assignments before the loop (e.g. `k = 0xFF;`).
    let mut const_assign_indices: HashMap<String, usize> = HashMap::new();
    for (idx, stmt) in stmts[decl_end..lp.loop_start].iter().enumerate() {
        if let Some((lhs, rhs)) = parse_simple_assign(stmt) {
            if is_ident(lhs) && parse_int(rhs).is_some() {
                const_locals.insert(lhs.to_string(), rhs.to_string());
                const_assign_indices.insert(lhs.to_string(), decl_end + idx);
            }
        }
    }

    // Analyze the loop body: every non-noop statement must be a cursor step or a byte store.
    let mut stepped: HashMap<String, usize> = HashMap::new();
    let mut cursor_order: Vec<String> = Vec::new();
    let mut stores_by_cursor: HashMap<String, Vec<ByteStore>> = HashMap::new();
    let mut used_const_locals: HashSet<String> = HashSet::new();

    for stmt in &lp.body_stmts {
        if is_noop_stmt(stmt) {
            continue;
        }
        if let Some(p) = parse_cursor_step(stmt) {
            *stepped.entry(p).or_insert(0) += 1;
            continue;
        }
        if let Some(mut st) = parse_byte_store(stmt) {
            // Resolve constant local if needed.
            if parse_int(&st.value_expr).is_none() {
                if let Some(lit) = const_locals.get(&st.value_expr) {
                    used_const_locals.insert(st.value_expr.clone());
                    st.value_expr = lit.clone();
                } else {
                    return None;
                }
            }
            if !stores_by_cursor.contains_key(&st.cursor) {
                cursor_order.push(st.cursor.clone());
            }
            stores_by_cursor.entry(st.cursor.clone()).or_default().push(st);
            continue;
        }
        return None;
    }

    if cursor_order.is_empty() || !stores_by_cursor.contains_key(&lp.bound_cursor) {
        return None;
    }

    // Validate each cursor: stepped once, 4 stores covering residues {0,1,2,3} mod 4 in [-4, 3],
    // all writing the same integer value.
    let mut cursor_vals: HashMap<String, String> = HashMap::new();
    for cursor in &cursor_order {
        if stepped.get(cursor).copied().unwrap_or(0) != 1 {
            return None;
        }
        let stores = &stores_by_cursor[cursor];
        if stores.len() != 4 {
            return None;
        }
        let first_val = parse_int(&stores[0].value_expr)?;
        let mut residues = [false; 4];
        for st in stores {
            if parse_int(&st.value_expr) != Some(first_val) {
                return None;
            }
            if st.offset < -4 || st.offset > 3 {
                return None;
            }
            let r = st.offset.rem_euclid(4) as usize;
            residues[r] = true;
        }
        if !residues.iter().all(|&b| b) {
            return None;
        }
        cursor_vals.insert(cursor.clone(), stores[0].value_expr.clone());
    }

    // Find cursor initializations before the loop.
    let mut cursor_bases: HashMap<String, (String, String)> = HashMap::new();
    let mut consumed_pre_indices: HashSet<usize> = HashSet::new();
    for idx in decl_end..lp.loop_start {
        if let Some((lhs, rhs)) = parse_simple_assign(&stmts[idx]) {
            if stores_by_cursor.contains_key(lhs) {
                let base = parse_symbol_base(rhs)?;
                cursor_bases.insert(lhs.to_string(), base);
                consumed_pre_indices.insert(idx);
            }
        }
    }
    if cursor_bases.len() != cursor_order.len() {
        return None;
    }

    // Resolve end symbol for trip-count inference.
    let end_expr = if let Some((_, ref rhs)) = lp.trailing_end_assign {
        rhs.as_str()
    } else {
        lp.bound_end.as_str()
    };
    let end_sym = parse_symbol_base(end_expr).map(|(_, sym)| sym);

    // Determine candidate trip counts N.
    let bound_base_sym = &cursor_bases[&lp.bound_cursor].1;
    let trip_counts: Vec<i64> = if let (Some(a), Some(b)) = (
        parse_symbol_addr(bound_base_sym),
        end_sym.as_deref().and_then(parse_symbol_addr),
    ) {
        if b > a && (b - a) % 4 == 0 && (b - a) <= 4096 {
            vec![(b - a) as i64]
        } else {
            return None;
        }
    } else if let Some(n) = find_array_size_in_decls(source_str, bound_base_sym)
        .or_else(|| find_array_size_in_decls(header_str, bound_base_sym))
    {
        vec![n]
    } else if end_sym.is_some() {
        vec![16, 8, 32, 64]
    } else {
        return None;
    };

    // Check which locals are still used outside the removed loop.
    let mut remaining_text = String::new();
    for (idx, stmt) in stmts[decl_end..lp.loop_start].iter().enumerate() {
        let abs_idx = decl_end + idx;
        if !consumed_pre_indices.contains(&abs_idx) {
            remaining_text.push_str(stmt);
            remaining_text.push('\n');
        }
    }
    for stmt in &stmts[lp.loop_end..] {
        remaining_text.push_str(stmt);
        remaining_text.push('\n');
    }

    // Drop cursor decls and used_const_locals if not referenced in remaining statements.
    let mut removed_locals: HashSet<String> = HashSet::new();
    for c in &cursor_order {
        if !contains_ident(&remaining_text, c) {
            removed_locals.insert(c.clone());
        }
    }
    for k in &used_const_locals {
        if !contains_ident(&remaining_text, k) {
            removed_locals.insert(k.clone());
            if let Some(&idx) = const_assign_indices.get(k) {
                consumed_pre_indices.insert(idx);
            }
        }
    }

    // Choose a fresh loop counter name.
    let counter_name = ["i", "idx", "j", "k"]
        .iter()
        .copied()
        .find(|&cand| !contains_ident(body_str, cand))
        .unwrap_or("i_reroll");

    // Check if trailing_end_assign is still needed after the loop.
    let keep_trailing_end = lp
        .trailing_end_assign
        .as_ref()
        .filter(|(var, _)| contains_ident(&remaining_text, var));

    let mut results = Vec::new();
    for n in trip_counts {
        let mut out = String::new();
        out.push('\n');
        out.push_str(&format!("    s32 {counter_name};\n"));
        for d in &decls {
            if !removed_locals.contains(&d.name) {
                out.push_str("    ");
                out.push_str(&d.raw);
                out.push('\n');
            }
        }
        out.push('\n');
        for (idx, stmt) in stmts[decl_end..lp.loop_start].iter().enumerate() {
            let abs_idx = decl_end + idx;
            if !consumed_pre_indices.contains(&abs_idx) {
                out.push_str("    ");
                out.push_str(stmt);
                out.push('\n');
            }
        }
        out.push_str(&format!("    for ({counter_name} = 0; {counter_name} < {n}; {counter_name}++) {{\n"));
        for cursor in &cursor_order {
            let (_, ref sym) = cursor_bases[cursor];
            let val = &cursor_vals[cursor];
            out.push_str(&format!("        {sym}[{counter_name}] = {val};\n"));
        }
        out.push_str("    }\n");
        if let Some((var, rhs)) = keep_trailing_end {
            out.push_str(&format!("    {var} = {rhs};\n"));
        }
        for stmt in &stmts[lp.loop_end..] {
            out.push_str("    ");
            out.push_str(stmt);
            out.push('\n');
        }
        results.push(out);
    }
    let array_syms = cursor_order
        .iter()
        .map(|c| cursor_bases[c].1.clone())
        .collect();
    Some(RerollOutput {
        bodies: results,
        array_syms,
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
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
    let source_str = to_string(source);
    let body_str = to_string(&clean[inner_start..inner_end]);
    let header_str = to_string(header);

    let Some(reroll) = try_reroll(&source_str, &body_str, &header_str) else {
        return vec![];
    };
    let extern_edits = find_scalar_extern_edits(&source_str, part.opening, &reroll.array_syms);

    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    for new_body in reroll.bodies {
        let mut all_edits = extern_edits.clone();
        all_edits.push((inner_start, inner_end, cs(&new_body)));
        let cand = edit(source, &all_edits);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_byte_fill_loop.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rerolls_m2c_do_while_dual_byte_fill_loop() {
        let src = cs(
            "M2C_UNK func_802011D0(M2C_UNK *);\n\
extern s32 gActiveEmitterCount;\n\
extern M2C_UNK gActiveEmitterIds;\n\
extern M2C_UNK gVoiceSlotEmitterMap;\n\
extern M2C_UNK sStrSoundBegin;\n\
\n\
void func_802021EC(void) {\n\
    M2C_UNK *var_a0;\n\
    M2C_UNK *var_v1;\n\
\n\
    func_802011D0(&sStrSoundBegin);\n\
    var_v1 = &gVoiceSlotEmitterMap;\n\
    var_a0 = &gActiveEmitterIds;\n\
    do {\n\
        var_v1 += 4;\n\
        M2C_FIELD(var_a0, s8 *, 1) = 0xFF;\n\
        M2C_FIELD(var_v1, s8 *, -3) = 0xFF;\n\
        M2C_FIELD(var_a0, s8 *, 2) = 0xFF;\n\
        M2C_FIELD(var_v1, s8 *, -2) = 0xFF;\n\
        M2C_FIELD(var_a0, s8 *, 3) = 0xFF;\n\
        M2C_FIELD(var_v1, s8 *, -1) = 0xFF;\n\
        var_a0 += 4;\n\
        M2C_FIELD(var_a0, s8 *, -4) = 0xFF;\n\
        M2C_FIELD(var_v1, s8 *, -4) = 0xFF;\n\
    } while (var_v1 != &gActiveEmitterCount);\n\
    gActiveEmitterCount = 0;\n\
}\n",
        );
        let res = variants(&src, &cs("func_802021EC"), &cs(""));
        assert!(!res.is_empty());
        let out = to_string(&res[0].1);
        assert!(out.contains("extern u8 gActiveEmitterIds[];"), "got:\n{out}");
        assert!(
            out.contains("extern u8 gVoiceSlotEmitterMap[];"),
            "got:\n{out}"
        );
        assert!(out.contains("for (i = 0; i < 16; i++)"), "got:\n{out}");
        assert!(
            out.contains("gActiveEmitterIds[i] = 0xFF;"),
            "got:\n{out}"
        );
        assert!(
            out.contains("gVoiceSlotEmitterMap[i] = 0xFF;"),
            "got:\n{out}"
        );
        assert!(out.contains("gActiveEmitterCount = 0;"), "got:\n{out}");
    }

    #[test]
    fn rerolls_saved_best_goto_dual_byte_fill_loop() {
        let src = cs(
            "s32 func_802011D0();\n\
extern char sStrSoundBegin[];\n\
extern char gActiveEmitterIds[];\n\
extern char gVoiceSlotEmitterMap[];\n\
extern u8 gActiveEmitterCount[];\n\
void func_802021EC(void)\n\
{\n\
  int __repair_constant = 0xFF;\n\
  s32 *var_a0;\n\
  s32 *__base_D_80256DE0;\n\
  s32 *var_v1;\n\
  func_802011D0(sStrSoundBegin);\n\
  var_a0 = gActiveEmitterIds;\n\
  var_v1 = (int) gVoiceSlotEmitterMap;\n\
  __repair_rows:\n\
  {\n\
    *((u8 *) (((char *) var_a0) + 1)) = 0xFF;\n\
    *((s8 *) (((char *) var_v1) + (-3))) = __repair_constant;\n\
    *((u8 *) (((char *) var_a0) + 2)) = __repair_constant;\n\
    *((s8 *) (((char *) var_v1) + (-2))) = __repair_constant;\n\
    *((u8 *) (((char *) var_a0) + 3)) = __repair_constant;\n\
    *((s8 *) (((char *) var_v1) + (-1))) = __repair_constant;\n\
 if (0) { }\n\
    var_v1++;\n\
    *((s8 *) (((char *) var_a0) + (-4))) = __repair_constant;\n\
    var_a0 += 4;\n\
    *((s8 *) (((char *) var_v1) + (-4))) = __repair_constant;\n\
  }\n\
\n\
  __base_D_80256DE0 = gActiveEmitterCount;\n\
  if (var_v1 != __base_D_80256DE0)\n\
  {\n\
 do { } while (0 != 0U);\n\
    goto __repair_rows;\n\
  }\n\
  *__base_D_80256DE0 = 0;\n\
}\n",
        );
        let res = variants(&src, &cs("func_802021EC"), &cs(""));
        assert!(!res.is_empty());
        let out = to_string(&res[0].1);
        assert!(out.contains("for (i = 0; i < 16; i++)"), "got:\n{out}");
        assert!(
            out.contains("gActiveEmitterIds[i] = 0xFF;"),
            "got:\n{out}"
        );
        assert!(
            out.contains("gVoiceSlotEmitterMap[i] = 0xFF;"),
            "got:\n{out}"
        );
        assert!(
            out.contains("__base_D_80256DE0 = gActiveEmitterCount;"),
            "got:\n{out}"
        );
        assert!(out.contains("*__base_D_80256DE0 = 0;"), "got:\n{out}");
    }

    #[test]
    fn infers_exact_trip_count_from_d_address_symbols() {
        let src = cs(
            "extern u8 D_80256DD0;\n\
extern u8 D_80256DE8;\n\
void clear_slots(void) {\n\
    u8 *p;\n\
    p = &D_80256DD0;\n\
    do {\n\
        p += 4;\n\
        M2C_FIELD(p, u8 *, -4) = 0;\n\
        M2C_FIELD(p, u8 *, -3) = 0;\n\
        M2C_FIELD(p, u8 *, -2) = 0;\n\
        M2C_FIELD(p, u8 *, -1) = 0;\n\
    } while (p != &D_80256DE8);\n\
}\n",
        );
        let res = variants(&src, &cs("clear_slots"), &cs(""));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("extern u8 D_80256DD0[];"), "got:\n{out}");
        assert!(out.contains("for (i = 0; i < 24; i++)"), "got:\n{out}");
        assert!(out.contains("D_80256DD0[i] = 0;"), "got:\n{out}");
    }

    #[test]
    fn ignores_non_constant_or_incomplete_unrolled_loop() {
        let src = cs(
            "extern u8 D_80256DD0;\n\
extern u8 D_80256DE0;\n\
void partial(u8 val) {\n\
    u8 *p;\n\
    p = &D_80256DD0;\n\
    do {\n\
        p += 4;\n\
        M2C_FIELD(p, u8 *, -4) = val;\n\
        M2C_FIELD(p, u8 *, -3) = val;\n\
        M2C_FIELD(p, u8 *, -2) = val;\n\
        M2C_FIELD(p, u8 *, -1) = val;\n\
    } while (p != &D_80256DE0);\n\
}\n",
        );
        assert!(variants(&src, &cs("partial"), &cs("")).is_empty());
    }
}
