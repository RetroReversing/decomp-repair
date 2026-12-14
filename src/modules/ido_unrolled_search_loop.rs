//! Rust-only repair: re-roll an IDO `-O2` unrolled early-return search loop that
//! `m2c` expanded into `0..=3` prologue checks plus a `U`-way unrolled `goto` loop
//! back into a single indexed `for` loop.
//!
//! Under IDO 7.1 `-O2`, a small fixed-count search loop such as:
//! ```c
//! for (i = 0; i < 50; i++) {
//!     if (arg1 == ((s16 *)(arg0 + 0x402))[i]) {
//!         return 1;
//!     }
//! }
//! return 0;
//! ```
//! is unrolled 4x with `50 % 4 = 2` prologue iterations and 12 four-element loop
//! iterations. `m2c` faithfully decompiles the unrolled assembly into two `if`
//! checks interleaved with loop counter/pointer setup (`var_v1 = 4; var_a2 = arg0 + 4;`),
//! followed by a `loop_4:` block with four `M2C_FIELD(var_a2, s16 *, ...)` checks and
//! `if (var_v1 == 0x64) return 0; goto loop_4;`. Compiling the unrolled form back under
//! IDO `-O2` cannot recover the compiler's own unrolled register allocation (stalling
//! at score 60 on `func_803138B4` in `aero-fighters-assaul`), whereas re-rolling it
//! back into the `for` loop matches at score 0.
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_unrolled_search_loop",
    families: &["ido_unrolled_search_loop"],
    needs: &["source", "name"],
    order: 62,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_unrolled_search_loop";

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
    let s = s.trim();
    if let Some(neg) = s.strip_prefix('-') {
        parse_int(neg).map(|v| -v)
    } else if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        i64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<i64>().ok()
    }
}

fn elem_size_of(ty: &str) -> Option<i64> {
    match ty.trim() {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => Some(1),
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(2),
        "s32" | "u32" | "int" | "signed int" | "unsigned int" | "f32" | "float" => Some(4),
        "s64" | "u64" | "f64" | "double" => Some(8),
        _ => None,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FieldLoad {
    ptr: String,
    elem_ty: String,
    offset: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SearchCheck {
    needle: String,
    op: String,
    load: FieldLoad,
    load_on_lhs: bool,
    ret_val: String,
}

/// Find the matching closing delimiter for `s[open_idx]` (`'('` or `'{'`).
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

/// Parse `if (<cond>) { <body> }` or `if (<cond>) <body>` into `(cond, body)`.
fn parse_if_stmt(stmt: &str) -> Option<(&str, &str)> {
    let s = stmt.trim();
    let rest = s.strip_prefix("if")?;
    if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let rest = rest.trim_start();
    if !rest.starts_with('(') {
        return None;
    }
    let close_p = find_matching(rest, 0, '(', ')')?;
    let cond = rest[1..close_p].trim();
    let after = rest[close_p + 1..].trim();
    let body = if let Some(inner) = after.strip_prefix('{') {
        let inner = inner.strip_suffix('}')?;
        inner.trim()
    } else {
        after
    };
    Some((cond, body))
}

/// Split a top-level binary comparison `lhs <op> rhs` (outside parentheses).
fn split_comparison(cond: &str) -> Option<(&str, &str, &str)> {
    let bytes = cond.as_bytes();
    let n = bytes.len();
    let mut depth = 0i32;
    let mut i = 0;
    while i < n {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'=' | b'!' | b'<' | b'>' if depth == 0 => {
                if i + 1 < n && bytes[i + 1] == b'=' {
                    let op = &cond[i..i + 2];
                    return Some((cond[..i].trim(), op, cond[i + 2..].trim()));
                }
                if bytes[i] == b'<' || bytes[i] == b'>' {
                    let op = &cond[i..i + 1];
                    return Some((cond[..i].trim(), op, cond[i + 1..].trim()));
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

fn parse_return_stmt(stmt: &str) -> Option<String> {
    let s = stmt.trim();
    let rest = s.strip_prefix("return")?;
    if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let rest = rest.trim().strip_suffix(';')?;
    let val = rest.trim();
    if val.is_empty() || val.contains(';') || val.contains('{') || val.contains('}') {
        return None;
    }
    Some(val.to_string())
}

fn parse_goto_stmt(stmt: &str) -> Option<String> {
    let s = stmt.trim();
    let rest = s.strip_prefix("goto")?;
    if rest
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        return None;
    }
    let label = rest.trim().strip_suffix(';')?.trim();
    if is_ident(label) {
        Some(label.to_string())
    } else {
        None
    }
}

fn parse_field_load(expr: &str) -> Option<FieldLoad> {
    let e = expr.trim();
    // 1. M2C_FIELD(ptr, T *, off)
    if let Some(rest) = e.strip_prefix("M2C_FIELD") {
        let rest = rest.trim_start();
        if rest.starts_with('(') && rest.ends_with(')') {
            let inner = &rest[1..rest.len() - 1];
            let parts: Vec<&str> = inner.split(',').collect();
            if parts.len() == 3 {
                let ptr = parts[0].trim();
                let ty_raw = parts[1].trim().strip_suffix('*')?.trim();
                let offset = parse_int(parts[2].trim())?;
                if is_ident(ptr) && elem_size_of(ty_raw).is_some() {
                    return Some(FieldLoad {
                        ptr: ptr.to_string(),
                        elem_ty: ty_raw.to_string(),
                        offset,
                    });
                }
            }
        }
    }
    // 2. *(T *)((u8 *)ptr + off) or *(T *)(ptr + off)
    if let Some(rest) = e.strip_prefix('*') {
        let rest = rest.trim_start();
        if rest.starts_with('(') {
            let close_ty = find_matching(rest, 0, '(', ')')?;
            let ty_raw = rest[1..close_ty].trim().strip_suffix('*')?.trim();
            elem_size_of(ty_raw)?;
            let addr = rest[close_ty + 1..].trim();
            if addr.starts_with('(') && addr.ends_with(')') {
                let mut inner = addr[1..addr.len() - 1].trim();
                // Strip optional leading `(u8 *)` / `(s8 *)` / `(char *)` cast.
                if inner.starts_with('(') {
                    if let Some(close_cast) = find_matching(inner, 0, '(', ')') {
                        let cast_ty = inner[1..close_cast].trim().strip_suffix('*').map(str::trim);
                        if matches!(cast_ty, Some("u8" | "s8" | "char")) {
                            inner = inner[close_cast + 1..].trim();
                        }
                    }
                }
                // Parse `ptr + off` or `ptr - off`.
                if let Some((lhs, rhs)) = inner.split_once('+') {
                    let ptr = lhs.trim();
                    let off = parse_int(rhs.trim())?;
                    if is_ident(ptr) {
                        return Some(FieldLoad {
                            ptr: ptr.to_string(),
                            elem_ty: ty_raw.to_string(),
                            offset: off,
                        });
                    }
                } else if let Some((lhs, rhs)) = inner.split_once('-') {
                    let ptr = lhs.trim();
                    let off = parse_int(rhs.trim())?;
                    if is_ident(ptr) {
                        return Some(FieldLoad {
                            ptr: ptr.to_string(),
                            elem_ty: ty_raw.to_string(),
                            offset: -off,
                        });
                    }
                }
            }
        }
    }
    None
}

fn parse_search_check(stmt: &str) -> Option<SearchCheck> {
    let (cond, body) = parse_if_stmt(stmt)?;
    let ret_val = parse_return_stmt(body)?;
    let (lhs, op, rhs) = split_comparison(cond)?;
    if let Some(load) = parse_field_load(rhs) {
        return Some(SearchCheck {
            needle: lhs.to_string(),
            op: op.to_string(),
            load,
            load_on_lhs: false,
            ret_val,
        });
    }
    if let Some(load) = parse_field_load(lhs) {
        return Some(SearchCheck {
            needle: rhs.to_string(),
            op: op.to_string(),
            load,
            load_on_lhs: true,
            ret_val,
        });
    }
    None
}

/// Split a function body into top-level statements (keeping `if (...) { ... }`,
/// labels `foo:`, and simple `...;` statements intact).
fn split_top_level(body: &str) -> Vec<String> {
    let chars: Vec<char> = body.chars().collect();
    let n = chars.len();
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        while i < n && chars[i].is_whitespace() {
            i += 1;
        }
        if i >= n {
            break;
        }
        let start = i;
        let mut depth_brace = 0i32;
        let mut depth_paren = 0i32;
        while i < n {
            match chars[i] {
                '(' => depth_paren += 1,
                ')' => depth_paren -= 1,
                '{' => depth_brace += 1,
                '}' => {
                    depth_brace -= 1;
                    if depth_brace == 0 && depth_paren == 0 {
                        i += 1;
                        break;
                    }
                }
                ';' if depth_brace == 0 && depth_paren == 0 => {
                    i += 1;
                    break;
                }
                ':' if depth_brace == 0 && depth_paren == 0 => {
                    let candidate: String = chars[start..i].iter().collect();
                    let t = candidate.trim();
                    if is_ident(t) {
                        i += 1;
                        break;
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let s: String = chars[start..i].iter().collect();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn is_local_decl(stmt: &str) -> bool {
    let Some(body) = stmt.trim().strip_suffix(';') else {
        return false;
    };
    if body.contains('=') || body.contains('(') {
        return false;
    }
    let mut tokens: Vec<&str> = body.split_whitespace().collect();
    if tokens.len() < 2 {
        return false;
    }
    if tokens[0] == "const" {
        tokens.remove(0);
    }
    if tokens.len() >= 2 && matches!(tokens[0], "unsigned" | "signed") {
        tokens.remove(0);
    }
    if tokens.len() < 2 {
        return false;
    }
    let base_ty = tokens[0].trim_end_matches('*');
    let known = matches!(
        base_ty,
        "s8" | "u8"
            | "s16"
            | "u16"
            | "s32"
            | "u32"
            | "s64"
            | "u64"
            | "f32"
            | "f64"
            | "int"
            | "short"
            | "char"
            | "long"
            | "void"
            | "float"
            | "double"
    ) || base_ty.starts_with("M2C_UNK");
    if !known {
        return false;
    }
    let last = tokens.last().unwrap().trim_start_matches('*');
    is_ident(last)
}

fn parse_simple_assign(stmt: &str) -> Option<(&str, &str)> {
    let body = stmt.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    if lhs.ends_with(['+', '-', '*', '/', '!', '<', '>']) || rhs.starts_with('=') {
        return None;
    }
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if is_ident(lhs) {
        Some((lhs, rhs))
    } else {
        None
    }
}

fn parse_add_assign(stmt: &str) -> Option<(&str, i64)> {
    let body = stmt.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once("+=")?;
    let lhs = lhs.trim();
    let step = parse_int(rhs.trim())?;
    if is_ident(lhs) {
        Some((lhs, step))
    } else {
        None
    }
}

fn try_reroll(body_str: &str, sig_str: &str) -> Option<String> {
    let stmts = split_top_level(body_str);
    if stmts.len() < 5 {
        return None;
    }

    // 1. Skip leading local declarations.
    let mut idx = 0;
    while idx < stmts.len() && is_local_decl(&stmts[idx]) {
        idx += 1;
    }

    // 2. Handle optional `arg0 = arg0_in; arg0_in = 0;` alias scaffolding.
    let mut base_alias: Option<(String, String)> = None;
    if idx + 1 < stmts.len() {
        if let (Some((lhs0, rhs0)), Some((lhs1, rhs1))) = (
            parse_simple_assign(&stmts[idx]),
            parse_simple_assign(&stmts[idx + 1]),
        ) {
            if is_ident(rhs0) && rhs0 == lhs1 && rhs1 == "0" {
                base_alias = Some((lhs0.to_string(), rhs0.to_string()));
                idx += 2;
            }
        }
    }

    // 3. Find the loop label (`label:`).
    let mut label_idx = None;
    let mut label_name = String::new();
    for (i, st) in stmts.iter().enumerate().skip(idx) {
        if let Some(lbl) = st.strip_suffix(':') {
            let lbl = lbl.trim();
            if is_ident(lbl) {
                label_idx = Some(i);
                label_name = lbl.to_string();
                break;
            }
        }
    }
    let label_idx = label_idx?;

    // 4. Parse prologue statements between `idx` and `label_idx`.
    let mut prologue_checks: Vec<SearchCheck> = Vec::new();
    let mut cnt_init: Option<(String, i64)> = None;
    let mut ptr_init: Option<(String, String, i64)> = None;

    for st in &stmts[idx..label_idx] {
        if let Some(chk) = parse_search_check(st) {
            prologue_checks.push(chk);
            continue;
        }
        if let Some((lhs, rhs)) = parse_simple_assign(st) {
            if let Some(val) = parse_int(rhs) {
                if cnt_init.is_some() {
                    return None;
                }
                cnt_init = Some((lhs.to_string(), val));
                continue;
            }
            if let Some((base, off_str)) = rhs.split_once('+') {
                let base = base.trim();
                if let Some(off) = parse_int(off_str.trim()) {
                    if is_ident(base) {
                        if ptr_init.is_some() {
                            return None;
                        }
                        ptr_init = Some((lhs.to_string(), base.to_string(), off));
                        continue;
                    }
                }
            }
            if is_ident(rhs) {
                if ptr_init.is_some() {
                    return None;
                }
                ptr_init = Some((lhs.to_string(), rhs.to_string(), 0));
                continue;
            }
        }
        return None;
    }

    if prologue_checks.len() > 3 {
        return None;
    }
    let (cnt_var, init_cnt) = cnt_init?;
    let (ptr_var, base_var, ptr_init_off) = ptr_init?;

    // 5. Parse loop body statements after `label_idx`.
    let body_stmts = &stmts[label_idx + 1..];
    if body_stmts.len() < 4 {
        return None;
    }

    // Check tail form: either
    //   [if (cnt == limit) { return ret_nf; }, goto label;]
    // or
    //   [if (cnt != limit) { goto label; }, return ret_nf;]
    let n_body = body_stmts.len();
    let (tail_cond, tail_if_body) = parse_if_stmt(&body_stmts[n_body - 2])?;
    let (tc_lhs, tc_op, tc_rhs) = split_comparison(tail_cond)?;
    if tc_lhs != cnt_var {
        return None;
    }
    let limit = parse_int(tc_rhs)?;
    let ret_not_found = if tc_op == "==" {
        let rnf = parse_return_stmt(tail_if_body)?;
        let go_lbl = parse_goto_stmt(&body_stmts[n_body - 1])?;
        if go_lbl != label_name {
            return None;
        }
        rnf
    } else if tc_op == "!=" {
        let go_lbl = parse_goto_stmt(tail_if_body)?;
        if go_lbl != label_name {
            return None;
        }
        parse_return_stmt(&body_stmts[n_body - 1])?
    } else {
        return None;
    };

    let mut body_checks: Vec<SearchCheck> = Vec::new();
    let mut cnt_step: Option<i64> = None;
    let mut ptr_step: Option<i64> = None;
    let mut ptr_step_before_checks = false;

    for st in &body_stmts[..n_body - 2] {
        if let Some(chk) = parse_search_check(st) {
            body_checks.push(chk);
            continue;
        }
        if let Some((var, step)) = parse_add_assign(st) {
            if var == cnt_var && cnt_step.is_none() {
                cnt_step = Some(step);
                continue;
            }
            if var == ptr_var && ptr_step.is_none() {
                ptr_step = Some(step);
                if body_checks.is_empty() {
                    ptr_step_before_checks = true;
                }
                continue;
            }
        }
        return None;
    }

    let unroll_factor = body_checks.len() as i64;
    if unroll_factor < 2 {
        return None;
    }
    let cnt_step = cnt_step?;
    let ptr_step = ptr_step?;

    // 6. Validate check uniformity and stride arithmetic.
    let first = &body_checks[0];
    let elem_ty = &first.load.elem_ty;
    let elem_size = elem_size_of(elem_ty)?;
    if ptr_step != unroll_factor * elem_size {
        return None;
    }

    for (k, chk) in body_checks.iter().enumerate() {
        if chk.needle != first.needle
            || chk.op != first.op
            || chk.load.ptr != ptr_var
            || chk.load.elem_ty != *elem_ty
            || chk.load_on_lhs != first.load_on_lhs
            || chk.ret_val != first.ret_val
        {
            return None;
        }
        if chk.load.offset != first.load.offset + (k as i64) * elem_size {
            return None;
        }
    }

    let eff_body_first_off = if ptr_step_before_checks {
        ptr_init_off + ptr_step + first.load.offset
    } else {
        ptr_init_off + first.load.offset
    };

    let base_off = if !prologue_checks.is_empty() {
        let p0 = &prologue_checks[0];
        for (k, chk) in prologue_checks.iter().enumerate() {
            if chk.needle != first.needle
                || chk.op != first.op
                || chk.load.ptr != base_var
                || chk.load.elem_ty != *elem_ty
                || chk.load_on_lhs != first.load_on_lhs
                || chk.ret_val != first.ret_val
            {
                return None;
            }
            if chk.load.offset != p0.load.offset + (k as i64) * elem_size {
                return None;
            }
        }
        let expected_body_off = p0.load.offset + (prologue_checks.len() as i64) * elem_size;
        if eff_body_first_off != expected_body_off {
            return None;
        }
        p0.load.offset
    } else {
        eff_body_first_off
    };

    if cnt_step <= 0 || limit <= init_cnt || (limit - init_cnt) % cnt_step != 0 {
        return None;
    }
    let n_iters = (limit - init_cnt) / cnt_step;
    let total_count = (prologue_checks.len() as i64) + n_iters * unroll_factor;
    if !(2..=4096).contains(&total_count) {
        return None;
    }

    // 7. Resolve real base name (unwrapping `arg0 = arg0_in; arg0_in = 0;` if present).
    let real_base = match &base_alias {
        Some((alias, orig)) if *alias == base_var => orig.as_str(),
        _ => base_var.as_str(),
    };

    // Pick a clean loop counter name not clashing with signature identifiers.
    let iter_var = if !contains_ident(sig_str, "i") {
        "i"
    } else if !contains_ident(sig_str, "idx") {
        "idx"
    } else {
        "__reroll_i"
    };

    let elem_expr = if base_off == 0 {
        format!("(({elem_ty} *){real_base})[{iter_var}]")
    } else if base_off > 0 {
        format!("(({elem_ty} *)((u8 *){real_base} + 0x{base_off:X}))[{iter_var}]")
    } else {
        let abs_off = -base_off;
        format!("(({elem_ty} *)((u8 *){real_base} - 0x{abs_off:X}))[{iter_var}]")
    };

    let cond = if first.load_on_lhs {
        format!("{elem_expr} {} {}", first.op, first.needle)
    } else {
        format!("{} {} {elem_expr}", first.needle, first.op)
    };

    let mut out = String::new();
    out.push_str(&format!("\n    s32 {iter_var};\n\n"));
    out.push_str(&format!(
        "    for ({iter_var} = 0; {iter_var} < {total_count}; {iter_var}++) {{\n"
    ));
    out.push_str(&format!("        if ({cond}) {{\n"));
    out.push_str(&format!("            return {};\n", first.ret_val));
    out.push_str("        }\n");
    out.push_str("    }\n");
    out.push_str(&format!("    return {ret_not_found};\n"));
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
    let sig_start = clean[..part.opening]
        .iter()
        .rposition(|&c| c == '(')
        .unwrap_or(0);
    let sig_str = to_string(&clean[sig_start..part.opening]);

    let Some(new_body) = try_reroll(&body_str, &sig_str) else {
        return vec![];
    };

    let mut out = Vec::new();
    let mut seen: HashSet<Vec<char>> = HashSet::new();
    let cand = edit(source, &[(inner_start, inner_end, cs(&new_body))]);
    if cand != source && seen.insert(cand.clone()) {
        out.push((cs(FAMILY), cand));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_unrolled_search_loop.variants" => {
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
    fn rerolls_m2c_four_way_unrolled_search_loop_with_alias() {
        let src = cs(
            "s32 func_803138B4(u8 *arg0_in, s32 arg1) {\n\
  u8 * arg0;\n\
    s32 var_v1;\n\
    u8 *var_a2;\n\
  arg0 = arg0_in;\n\
  arg0_in = 0;\n\
\n\
    if (arg1 == M2C_FIELD(arg0, s16 *, 0x402)) {\n\
        return 1;\n\
    }\n\
    var_v1 = 4;\n\
    var_a2 = arg0 + 4;\n\
    if (arg1 == M2C_FIELD(arg0, s16 *, 0x404)) {\n\
        return 1;\n\
    }\n\
loop_4:\n\
    var_v1 += 8;\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x402)) {\n\
        return 1;\n\
    }\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x404)) {\n\
        return 1;\n\
    }\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x406)) {\n\
        return 1;\n\
    }\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x408)) {\n\
        return 1;\n\
    }\n\
    var_a2 += 8;\n\
    if (var_v1 == 0x64) {\n\
        return 0;\n\
    }\n\
    goto loop_4;\n\
}\n",
        );
        let res = variants(&src, &cs("func_803138B4"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("for (i = 0; i < 50; i++)"), "got:\n{out}");
        assert!(
            out.contains("if (arg1 == ((s16 *)((u8 *)arg0_in + 0x402))[i])"),
            "got:\n{out}"
        );
        assert!(out.contains("return 1;"), "got:\n{out}");
        assert!(out.contains("return 0;"), "got:\n{out}");
    }

    #[test]
    fn rerolls_raw_m2c_draft_without_alias_and_ne_tail() {
        let src = cs(
            "s32 search_words(u8 *arg0, s32 key) {\n\
    s32 cnt;\n\
    u8 *p;\n\
    cnt = 0;\n\
    p = arg0;\n\
loop_1:\n\
    cnt += 16;\n\
    if (*(s32 *)((u8 *)p + 0x10) == key) {\n\
        return 1;\n\
    }\n\
    if (*(s32 *)((u8 *)p + 0x14) == key) {\n\
        return 1;\n\
    }\n\
    if (*(s32 *)((u8 *)p + 0x18) == key) {\n\
        return 1;\n\
    }\n\
    if (*(s32 *)((u8 *)p + 0x1C) == key) {\n\
        return 1;\n\
    }\n\
    p += 16;\n\
    if (cnt != 64) {\n\
        goto loop_1;\n\
    }\n\
    return 0;\n\
}\n",
        );
        let res = variants(&src, &cs("search_words"));
        assert_eq!(res.len(), 1);
        let out = to_string(&res[0].1);
        assert!(out.contains("for (i = 0; i < 16; i++)"), "got:\n{out}");
        assert!(
            out.contains("if (((s32 *)((u8 *)arg0 + 0x10))[i] == key)"),
            "got:\n{out}"
        );
    }

    #[test]
    fn ignores_non_uniform_checks() {
        let src = cs(
            "s32 not_unrolled(u8 *arg0, s32 arg1) {\n\
    s32 var_v1;\n\
    u8 *var_a2;\n\
    var_v1 = 0;\n\
    var_a2 = arg0;\n\
loop_4:\n\
    var_v1 += 8;\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x402)) {\n\
        return 1;\n\
    }\n\
    if (arg1 == M2C_FIELD(var_a2, s16 *, 0x410)) {\n\
        return 1;\n\
    }\n\
    var_a2 += 8;\n\
    if (var_v1 == 0x64) {\n\
        return 0;\n\
    }\n\
    goto loop_4;\n\
}\n",
        );
        assert!(variants(&src, &cs("not_unrolled")).is_empty());
    }
}
