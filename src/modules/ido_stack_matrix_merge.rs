//! Rust-only repair: merge a split or tail-overlapped 4x4 float matrix on the stack (`char spX[0x20..0x3C]` or
//! `f32 spX[16]` plus float tail locals `spY` / `spY[K]` inside `[X + 0x30, X + 0x40)`) into `f32 spX[4][4]` or
//! `f32 spX[16]`, strip `*(s32 *)&` / `*(s32 *)` bit-pun casts on folded float call arguments (updating the
//! callee's prototype parameter to `f32`), order `spXX` stack declarations (arrays and scalars) highest-offset
//! first for IDO, optionally sink leading non-`spXX` scalars below `spXX` (and merge non-overlapping `temp_*`
//! scalar pairs to shrink IDO's frame), optionally stage a leading `if (call(...) <op> rhs)` return value into
//! an `s32` local filling a 4-byte gap immediately above the matrix (`next_higher_sp == X + 0x44`), and
//! optionally pad remaining 4-byte-aligned gaps between consecutive `spXX` declarations with `s32 __repair_pad_<hex>[N]`.
//!
//! ```text
//! f32 sp98[2];                         char spA0[0x8];
//! f32 sp90[2];                         f32 sp98[2];
//! char spA0[0x8];                 ->   f32 sp90[2];
//! f32 sp7C[3];                         s32 __repair_cond_ret;
//! char sp4C[0x30];                     f32 sp4C[4][4];
//! ...                                  ...
//! if (f(...) > 0) {                    __repair_cond_ret = f(...);
//!     sp3C[2] = sp7C[0];               if (__repair_cond_ret > 0) {
//!                                          sp3C[2] = sp4C[3][0];
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2`, `func_802C35B8` in Aero Fighters Assault, score 5 -> 0 from `plain.c`):
//! m2c splits a 64-byte (`0x40`) `Mtx` (`f32[4][4]`) whose fourth row's `x, y, z` elements are copied out and
//! restored around `math_mtx4Identity` into `char sp4C[0x30]` (rows 0..2) plus `f32 sp7C[3]` (row 3's first
//! three floats), losing the 4 bytes of `sp4C[3][3]` at `0x88`. IDO lays out stack locals highest-offset first
//! in declaration order, and reserves a 4-byte stack slot for each declared `s32` local even when its value
//! stays in a register. Merging the split matrix into `f32 sp4C[4][4]`, sorting `spXX` arrays descending by
//! hex offset, and capturing the leading `if (call(...) > 0)` return value in an `s32` local at `0x8C`
//! reproduces the exact `0xA8` stack frame and all slot offsets.
use super::aero_text::{match_close, text};
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_stack_matrix_merge",
    families: &["ido_stack_matrix_merge"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_stack_matrix_merge";
const COND_LOCAL: &str = "__repair_cond_ret";

fn parse_uint(s: &str) -> Option<usize> {
    let s = s.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        usize::from_str_radix(h, 16).ok()
    } else {
        s.parse().ok()
    }
}

fn sp_offset(ident: &str) -> Option<usize> {
    let hex = ident.strip_prefix("sp")?;
    if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    usize::from_str_radix(hex, 16).ok()
}

fn strip_qualifiers(ty: &str) -> String {
    ty.split_whitespace()
        .filter(|w| !matches!(*w, "volatile" | "const"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn elem_size(ty: &str) -> Option<usize> {
    match strip_qualifiers(ty).as_str() {
        "char" | "s8" | "u8" | "signed char" | "unsigned char" => Some(1),
        "short" | "s16" | "u16" | "signed short" | "unsigned short" => Some(2),
        "int" | "unsigned" | "unsigned int" | "s32" | "u32" | "f32" | "float" | "long" => Some(4),
        "f64" | "double" | "s64" | "u64" => Some(8),
        _ => None,
    }
}

fn is_float_ty(ty: &str) -> bool {
    matches!(strip_qualifiers(ty).as_str(), "f32" | "float")
}

fn is_word_int_ty(ty: &str) -> bool {
    matches!(strip_qualifiers(ty).as_str(), "s32" | "u32" | "int" | "unsigned" | "unsigned int")
}

#[derive(Clone, Debug)]
struct DeclLine {
    line_idx: usize,
    indent: String,
    raw: String,
    sp_name: Option<String>,
    sp_off: Option<usize>,
    elem_ty: Option<String>,
    byte_size: Option<usize>,
    is_array: bool,
    var_name: Option<String>,
}

fn parse_decl_line(line_idx: usize, line: &str) -> Option<DeclLine> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    // Stop scanning declarations at control flow, labels, or statements with '=' or '('.
    if trimmed.starts_with("if")
        || trimmed.starts_with("for")
        || trimmed.starts_with("while")
        || trimmed.starts_with("do")
        || trimmed.starts_with("switch")
        || trimmed.starts_with("return")
        || trimmed.starts_with("goto")
        || trimmed.contains('(')
        || trimmed.contains('=')
        || !trimmed.ends_with(';')
    {
        return None;
    }
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    let arr_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?)\s+(sp[0-9A-Fa-f]+)\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]\s*;$");
    let chars = cs(trimmed);
    if let Some(m) = arr_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let name = text(&chars, m[4].unwrap(), m[5].unwrap());
        let count_str = text(&chars, m[6].unwrap(), m[7].unwrap());
        let off = sp_offset(&name);
        let esz = elem_size(&ty);
        let count = parse_uint(&count_str);
        let bsz = esz.and_then(|e| count.map(|c| e * c));
        return Some(DeclLine {
            line_idx,
            indent,
            raw: line.to_string(),
            sp_name: Some(name.clone()),
            sp_off: off,
            elem_ty: Some(ty),
            byte_size: bsz,
            is_array: true,
            var_name: Some(name),
        });
    }
    // Scalar `spXX` declaration (e.g. `u32 sp64;`, `int sp60;`, `void *sp48;`)
    let sp_scalar_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?(?:\s+|\s*\*+\s*))(sp[0-9A-Fa-f]+)\s*;$");
    if let Some(m) = sp_scalar_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let name = text(&chars, m[4].unwrap(), m[5].unwrap());
        let off = sp_offset(&name);
        let bsz = if ty.contains('*') { Some(4) } else { elem_size(&ty) };
        if off.is_some() && bsz.is_some() {
            return Some(DeclLine {
                line_idx,
                indent,
                raw: line.to_string(),
                sp_name: Some(name.clone()),
                sp_off: off,
                elem_ty: Some(ty),
                byte_size: bsz,
                is_array: false,
                var_name: Some(name),
            });
        }
    }
    // Non-array local declaration (e.g. `unsigned temp_v0;`, `s32 n;`, `void *temp_v0;`)
    let scalar_re = re(r"^([A-Za-z_][A-Za-z0-9_\s]*?(?:\s+|\s*\*+\s*))([A-Za-z_][A-Za-z0-9_]*)\s*;$");
    if let Some(m) = scalar_re.match_at(&chars, 0) {
        let ty = text(&chars, m[2].unwrap(), m[3].unwrap());
        let vname = text(&chars, m[4].unwrap(), m[5].unwrap());
        let bsz = if ty.contains('*') { Some(4) } else { elem_size(&ty).or(Some(4)) };
        return Some(DeclLine {
            line_idx,
            indent,
            raw: line.to_string(),
            sp_name: None,
            sp_off: None,
            elem_ty: Some(ty.trim().to_string()),
            byte_size: bsz,
            is_array: false,
            var_name: Some(vname),
        });
    }
    None
}

fn format_matrix_elem(base_name: &str, flat_1d: bool, delta: usize) -> String {
    if flat_1d {
        format!("{base_name}[{}]", 12 + delta)
    } else {
        format!("{base_name}[3][{delta}]")
    }
}

/// Rewrite all references to a single tail local (`spHI` scalar or `spHI[K]` array) into `base_name[12+...]`
/// or `base_name[3][...]`, also stripping `*(s32 *)&` / `*(s32 *)` bit-pun casts when passed to a callee
/// (recording `(callee, arg_idx)` so its prototype can be updated from `s32` to `f32`).
fn replace_tail_uses(
    body: &str,
    tail_name: &str,
    tail_is_array: bool,
    delta: usize,
    base_name: &str,
    flat_1d: bool,
    punned_calls: &mut Vec<(String, usize)>,
) -> String {
    let mut cur = body.to_string();

    // Helper: detect enclosing `callee(arg0, arg1, ...)` at byte/char position `pos` in `chars`.
    let record_call_arg = |chars: &[char], pos: usize, out_calls: &mut Vec<(String, usize)>| {
        let mut depth = 0i32;
        let mut commas = 0usize;
        let mut k = pos;
        while k > 0 {
            k -= 1;
            match chars[k] {
                ')' | ']' => depth += 1,
                '(' => {
                    if depth == 0 {
                        // Read identifier immediately before '('
                        let mut end = k;
                        while end > 0 && chars[end - 1].is_whitespace() {
                            end -= 1;
                        }
                        let mut start = end;
                        while start > 0 && (chars[start - 1].is_ascii_alphanumeric() || chars[start - 1] == '_') {
                            start -= 1;
                        }
                        if start < end {
                            let callee: String = chars[start..end].iter().collect();
                            if !matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
                                if !out_calls.iter().any(|(c, i)| c == &callee && *i == commas) {
                                    out_calls.push((callee, commas));
                                }
                            }
                        }
                        break;
                    }
                    depth -= 1;
                }
                '[' => depth -= 1,
                ',' if depth == 0 => commas += 1,
                ';' | '{' | '}' if depth == 0 => break,
                _ => {}
            }
        }
    };

    if tail_is_array {
        // 1a. `*(s32 *)&tail[n]` or `*(u32 *)&tail[n]`
        let pun_idx_re = re(&format!(
            r"\*\s*\(\s*(?:s32|u32|int|unsigned)\s*\*\s*\)\s*&\s*\b{}\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]",
            tail_name
        ));
        let chars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 32);
        let mut last = 0;
        for m in finditer(&pun_idx_re, &chars, 0, chars.len()) {
            let a = m[0].unwrap();
            let b = m[1].unwrap();
            let idx_str = text(&chars, m[2].unwrap(), m[3].unwrap());
            if let Some(n) = parse_uint(&idx_str) {
                record_call_arg(&chars, a, punned_calls);
                out.extend(chars[last..a].iter());
                out.push_str(&format_matrix_elem(base_name, flat_1d, delta + n));
                last = b;
            }
        }
        out.extend(chars[last..].iter());
        cur = out;

        // 1b. `*(s32 *)tail` or `*(u32 *)tail` (without `[`)
        let pun_base_re = re(&format!(
            r"\*\s*\(\s*(?:s32|u32|int|unsigned)\s*\*\s*\)\s*\b{}\b(?!\s*\[)",
            tail_name
        ));
        let chars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 32);
        let mut last = 0;
        for m in finditer(&pun_base_re, &chars, 0, chars.len()) {
            let a = m[0].unwrap();
            let b = m[1].unwrap();
            record_call_arg(&chars, a, punned_calls);
            out.extend(chars[last..a].iter());
            out.push_str(&format_matrix_elem(base_name, flat_1d, delta));
            last = b;
        }
        out.extend(chars[last..].iter());
        cur = out;

        // 1c. `tail[expr]`
        let chars = cs(&cur);
        let pat = re(&format!(r"\b{}\s*\[", tail_name));
        let mut out = String::with_capacity(cur.len() + 32);
        let mut last = 0;
        for m in finditer(&pat, &chars, 0, chars.len()) {
            let a = m[0].unwrap();
            let b = m[1].unwrap();
            out.extend(chars[last..a].iter());
            if let Some(close) = match_close(&chars, b - 1) {
                let idx_str = text(&chars, b, close);
                if let Some(n) = parse_uint(&idx_str) {
                    out.push_str(&format_matrix_elem(base_name, flat_1d, delta + n));
                    last = close + 1;
                    continue;
                }
                if flat_1d {
                    out.push_str(&format!("{base_name}[{} + ({})]", 12 + delta, idx_str.trim()));
                } else if delta == 0 {
                    out.push_str(&format!("{base_name}[3][{}]", idx_str.trim()));
                } else {
                    out.push_str(&format!("{base_name}[3][{delta} + ({})]", idx_str.trim()));
                }
                last = close + 1;
                continue;
            }
            out.push_str(base_name);
            if flat_1d {
                out.push_str(&format!("[{} + ", 12 + delta));
            } else {
                out.push_str("[3][");
            }
            last = b;
        }
        out.extend(chars[last..].iter());
        cur = out;
    } else {
        // 2a. Scalar `*(s32 *)&tail` or `*(u32 *)&tail`
        let pun_scalar_re = re(&format!(
            r"\*\s*\(\s*(?:s32|u32|int|unsigned)\s*\*\s*\)\s*&\s*\b{}\b",
            tail_name
        ));
        let chars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 32);
        let mut last = 0;
        for m in finditer(&pun_scalar_re, &chars, 0, chars.len()) {
            let a = m[0].unwrap();
            let b = m[1].unwrap();
            record_call_arg(&chars, a, punned_calls);
            out.extend(chars[last..a].iter());
            out.push_str(&format_matrix_elem(base_name, flat_1d, delta));
            last = b;
        }
        out.extend(chars[last..].iter());
        cur = out;

        // 2b. Standalone scalar `\btail\b`
        let pat = re(&format!(r"\b{}\b", tail_name));
        let chars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 32);
        let mut last = 0;
        let repl = format_matrix_elem(base_name, flat_1d, delta);
        for m in finditer(&pat, &chars, 0, chars.len()) {
            let a = m[0].unwrap();
            let b = m[1].unwrap();
            out.extend(chars[last..a].iter());
            out.push_str(&repl);
            last = b;
        }
        out.extend(chars[last..].iter());
        cur = out;
    }

    cur
}

/// Update top-level prototype parameter types from 32-bit int (`s32`/`u32`/`int`/`unsigned`/`M2C_UNK32`)
/// to `f32` for `(callee, arg_idx)` pairs where we stripped a `*(s32 *)&` float bit-pun cast.
fn update_prototypes_for_float_args(prefix: &str, punned_calls: &[(String, usize)]) -> String {
    if punned_calls.is_empty() {
        return prefix.to_string();
    }
    let mut cur = prefix.to_string();
    let mut by_callee: std::collections::BTreeMap<&str, Vec<usize>> = std::collections::BTreeMap::new();
    for (callee, idx) in punned_calls {
        by_callee.entry(callee.as_str()).or_default().push(*idx);
    }
    for (callee, indices) in by_callee {
        let pat = re(&format!(r"\b{}\s*\(([^;{{}}]*)\)\s*;", callee));
        let chars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 16);
        let mut last = 0;
        for m in finditer(&pat, &chars, 0, chars.len()) {
            let pa = m[2].unwrap();
            let pb = m[3].unwrap();
            let params_str = text(&chars, pa, pb);
            let mut parts: Vec<String> = params_str.split(',').map(|s| s.to_string()).collect();
            let mut changed = false;
            for &idx in &indices {
                if idx < parts.len() {
                    let trimmed = parts[idx].trim();
                    if matches!(trimmed, "s32" | "u32" | "int" | "unsigned" | "M2C_UNK32") {
                        let lead: String = parts[idx].chars().take_while(|c| c.is_whitespace()).collect();
                        parts[idx] = format!("{lead}f32");
                        changed = true;
                    }
                }
            }
            if changed {
                out.extend(chars[last..pa].iter());
                out.push_str(&parts.join(","));
                last = pb;
            }
        }
        out.extend(chars[last..].iter());
        cur = out;
    }
    cur
}

/// Update top-level prototype pointer parameter types from `s32 *` / `u32 *` / `int *` to `f32 *`
/// when a word-array matrix base (`s32 spXX[12]` -> `f32 spXX[16]`) is passed directly as an argument.
fn update_prototypes_for_matrix_arg(prefix: &str, body: &str, base_name: &str) -> String {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\b(?!\s*\[)", base_name));
    let mut matrix_calls: Vec<(String, usize)> = vec![];
    for m in finditer(&pat, &chars, 0, chars.len()) {
        let pos = m[0].unwrap();
        let end_pos = m[1].unwrap();
        // Check that base_name is a bare argument (preceded by '(' or ',' and followed by ',' or ')')
        let mut before = pos;
        while before > 0 && chars[before - 1].is_whitespace() {
            before -= 1;
        }
        let mut after = end_pos;
        while after < chars.len() && chars[after].is_whitespace() {
            after += 1;
        }
        if before == 0
            || !matches!(chars[before - 1], '(' | ',')
            || after >= chars.len()
            || !matches!(chars[after], ',' | ')')
        {
            continue;
        }
        let mut depth = 0i32;
        let mut commas = 0usize;
        let mut k = pos;
        while k > 0 {
            k -= 1;
            match chars[k] {
                ')' | ']' => depth += 1,
                '(' => {
                    if depth == 0 {
                        let mut end = k;
                        while end > 0 && chars[end - 1].is_whitespace() {
                            end -= 1;
                        }
                        let mut start = end;
                        while start > 0 && (chars[start - 1].is_ascii_alphanumeric() || chars[start - 1] == '_') {
                            start -= 1;
                        }
                        if start < end {
                            let callee: String = chars[start..end].iter().collect();
                            if !matches!(callee.as_str(), "if" | "while" | "for" | "switch" | "return") {
                                if !matrix_calls.iter().any(|(c, i)| c == &callee && *i == commas) {
                                    matrix_calls.push((callee, commas));
                                }
                            }
                        }
                        break;
                    }
                    depth -= 1;
                }
                '[' => depth -= 1,
                ',' if depth == 0 => commas += 1,
                ';' | '{' | '}' if depth == 0 => break,
                _ => {}
            }
        }
    }
    if matrix_calls.is_empty() {
        return prefix.to_string();
    }
    let mut cur = prefix.to_string();
    let mut by_callee: std::collections::BTreeMap<&str, Vec<usize>> = std::collections::BTreeMap::new();
    for (callee, idx) in &matrix_calls {
        by_callee.entry(callee.as_str()).or_default().push(*idx);
    }
    for (callee, indices) in by_callee {
        let pat = re(&format!(r"\b{}\s*\(([^;{{}}]*)\)\s*;", callee));
        let pchars = cs(&cur);
        let mut out = String::with_capacity(cur.len() + 16);
        let mut last = 0;
        for m in finditer(&pat, &pchars, 0, pchars.len()) {
            let pa = m[2].unwrap();
            let pb = m[3].unwrap();
            let params_str = text(&pchars, pa, pb);
            let mut parts: Vec<String> = params_str.split(',').map(|s| s.to_string()).collect();
            let mut changed = false;
            for &idx in &indices {
                if idx < parts.len() {
                    let norm: String = parts[idx].split_whitespace().collect::<Vec<_>>().join(" ");
                    if matches!(norm.as_str(), "s32 *" | "s32*" | "u32 *" | "u32*" | "int *" | "int*") {
                        let lead: String = parts[idx].chars().take_while(|c| c.is_whitespace()).collect();
                        parts[idx] = format!("{lead}f32 *");
                        changed = true;
                    }
                }
            }
            if changed {
                out.extend(pchars[last..pa].iter());
                out.push_str(&parts.join(","));
                last = pb;
            }
        }
        out.extend(pchars[last..].iter());
        cur = out;
    }
    cur
}

/// Find the innermost `{ ... }` block inside `body` that strictly encloses every reference to `ident`.
/// Returns `(open_brace_char_idx, inner_indent)` if such an inner block exists.
fn find_innermost_block_for_ident(body: &str, ident: &str) -> Option<(usize, String)> {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\b", ident));
    let mut min_pos = usize::MAX;
    let mut max_pos = 0usize;
    let mut count = 0usize;
    for m in finditer(&pat, &chars, 0, chars.len()) {
        let a = m[0].unwrap();
        let b = m[1].unwrap();
        min_pos = min_pos.min(a);
        max_pos = max_pos.max(b);
        count += 1;
    }
    if count == 0 {
        return None;
    }
    // Scan matching `{ ... }` pairs in `chars`.
    let mut stack: Vec<usize> = vec![];
    let mut best_open: Option<usize> = None;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '{' => stack.push(i),
            '}' => {
                if let Some(open) = stack.pop() {
                    if open < min_pos && max_pos <= i {
                        if best_open.map_or(true, |b| open > b) {
                            best_open = Some(open);
                        }
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    let open = best_open?;
    // Determine indentation of the first non-empty line after `{`.
    let after: String = chars[open + 1..].iter().collect();
    let inner_indent = after
        .split('\n')
        .skip(1)
        .find(|l| !l.trim().is_empty())
        .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect::<String>())
        .unwrap_or_else(|| "        ".to_string());
    Some((open, inner_indent))
}

/// Insert `decl_raw` (re-indented to `inner_indent`) right after the `{` at `open_char_idx` in `body`.
fn insert_decl_in_block(body: &str, open_char_idx: usize, inner_indent: &str, decl_raw: &str) -> String {
    let chars = cs(body);
    let mut out = String::with_capacity(body.len() + decl_raw.len() + 16);
    out.extend(chars[..=open_char_idx].iter());
    out.push('\n');
    out.push_str(inner_indent);
    out.push_str(decl_raw.trim());
    out.extend(chars[open_char_idx + 1..].iter());
    out
}

/// Inline a single-def, single-use `temp_*` local (`temp_x = <rhs>;` ... `<use of temp_x>`),
/// removing its assignment statement and substituting `(<rhs>)` at its sole use site,
/// provided no identifier in `<rhs>` is reassigned between def and use.
fn inline_single_use_temp(body: &str, var_name: &str) -> Option<String> {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\b", var_name));
    let matches: Vec<(usize, usize)> = finditer(&pat, &chars, 0, chars.len())
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect();
    if matches.len() != 2 {
        return None;
    }
    let (def_a, def_b) = matches[0];
    let (use_a, use_b) = matches[1];
    // Verify def is at the start of its line: `<indent><var_name> = <rhs>;`
    let mut line_start = def_a;
    while line_start > 0 && chars[line_start - 1] != '\n' {
        line_start -= 1;
    }
    if chars[line_start..def_a].iter().any(|c| !c.is_whitespace()) {
        return None;
    }
    let mut k = def_b;
    while k < chars.len() && chars[k].is_whitespace() {
        k += 1;
    }
    if k >= chars.len() || chars[k] != '=' || (k + 1 < chars.len() && chars[k + 1] == '=') {
        return None;
    }
    k += 1;
    while k < chars.len() && chars[k].is_whitespace() {
        k += 1;
    }
    let rhs_start = k;
    let mut line_end = rhs_start;
    while line_end < chars.len() && chars[line_end] != '\n' {
        line_end += 1;
    }
    let rhs_line = text(&chars, rhs_start, line_end);
    let rhs = rhs_line.trim_end().strip_suffix(';')?.trim();
    if rhs.is_empty() || rhs.contains(';') || rhs.contains('=') {
        return None;
    }
    // Check that use is not an LHS assignment (`var_name = ...`)
    let mut uk = use_b;
    while uk < chars.len() && chars[uk].is_whitespace() {
        uk += 1;
    }
    if uk < chars.len() && chars[uk] == '=' && (uk + 1 >= chars.len() || chars[uk + 1] != '=') {
        return None;
    }
    // Ensure no identifier in `rhs` is assigned between `line_end` and `use_a`
    let between = text(&chars, line_end, use_a);
    let id_re = re(r"\b[A-Za-z_][A-Za-z0-9_]*\b");
    let rhs_chars = cs(rhs);
    for m in finditer(&id_re, &rhs_chars, 0, rhs_chars.len()) {
        let id = text(&rhs_chars, m[0].unwrap(), m[1].unwrap());
        if matches!(id.as_str(), "s8" | "u8" | "s16" | "u16" | "s32" | "u32" | "f32" | "f64" | "char" | "void") {
            continue;
        }
        let assign_re = re(&format!(r"\b{}\s*(?:\+\+|--|[+\-*/%&|^]?=(?!=))", id));
        let bchars = cs(&between);
        if !finditer(&assign_re, &bchars, 0, bchars.len()).is_empty() {
            return None;
        }
    }
    let repl = if rhs.starts_with('(') && rhs.ends_with(')') {
        rhs.to_string()
    } else {
        format!("({rhs})")
    };
    let mut out = String::with_capacity(body.len() + repl.len());
    // Remove the assignment line (including trailing newline if present)
    let after_def = if line_end < chars.len() && chars[line_end] == '\n' {
        line_end + 1
    } else {
        line_end
    };
    out.extend(chars[..line_start].iter());
    out.extend(chars[after_def..use_a].iter());
    out.push_str(&repl);
    out.extend(chars[use_b..].iter());
    Some(out)
}

/// Extract stem of an m2c-numbered temporary name (`temp_v0_3` -> `temp_v0`, `temp_v0` -> `temp_v0`).
fn temp_stem(name: &str) -> Option<&str> {
    if !name.starts_with("temp_") {
        return None;
    }
    if let Some((stem, tail)) = name.rsplit_once('_') {
        if !tail.is_empty() && tail.chars().all(|c| c.is_ascii_digit()) && stem.starts_with("temp_") {
            return Some(stem);
        }
    }
    Some(name)
}

/// Check whether `name1` and `name2` have strictly non-overlapping occurrences in `body`
/// (every reference to `name1` precedes the first reference to `name2`).
fn temps_non_overlapping(body: &str, name1: &str, name2: &str) -> bool {
    let chars = cs(body);
    let r1 = re(&format!(r"\b{}\b", name1));
    let r2 = re(&format!(r"\b{}\b", name2));
    let last1 = finditer(&r1, &chars, 0, chars.len()).into_iter().filter_map(|m| m[1]).max();
    let first2 = finditer(&r2, &chars, 0, chars.len()).into_iter().filter_map(|m| m[0]).min();
    match (last1, first2) {
        (Some(l1), Some(f2)) => l1 < f2,
        _ => false,
    }
}

fn replace_ident(body: &str, old_name: &str, new_name: &str) -> String {
    let chars = cs(body);
    let pat = re(&format!(r"\b{}\b", old_name));
    let mut out = String::with_capacity(body.len());
    let mut last = 0;
    for m in finditer(&pat, &chars, 0, chars.len()) {
        let a = m[0].unwrap();
        let b = m[1].unwrap();
        out.extend(chars[last..a].iter());
        out.push_str(new_name);
        last = b;
    }
    out.extend(chars[last..].iter());
    out
}

/// Try to stage the leading `if (<call_expr> <relop> <rhs>)` in `body_after_decls` into
/// `COND_LOCAL = <call_expr>;\n<indent>if (COND_LOCAL <relop> <rhs>)`.
fn stage_leading_if_call(body_after_decls: &str) -> Option<String> {
    let chars = cs(body_after_decls);
    let if_re = re(r"\bif\s*\(");
    let m = finditer(&if_re, &chars, 0, chars.len()).into_iter().next()?;
    let if_start = m[0].unwrap();
    // Ensure only whitespace/comments precede this `if`
    if body_after_decls[..if_start].chars().any(|c| !c.is_whitespace()) {
        return None;
    }
    let open = m[1].unwrap() - 1;
    let close = match_close(&chars, open)?;
    let cond_str = text(&chars, open + 1, close);
    // Find a top-level relational operator (`>`, `<`, `>=`, `<=`, `==`, `!=`) at paren depth 0
    let cond_chars = cs(&cond_str);
    let mut depth = 0i32;
    let mut op_pos: Option<(usize, usize)> = None;
    let mut i = 0;
    while i < cond_chars.len() {
        match cond_chars[i] {
            '(' => depth += 1,
            ')' => depth -= 1,
            '>' | '<' | '=' | '!' if depth == 0 => {
                if i + 1 < cond_chars.len() && cond_chars[i + 1] == '=' {
                    op_pos = Some((i, i + 2));
                    break;
                } else if cond_chars[i] == '>' || cond_chars[i] == '<' {
                    op_pos = Some((i, i + 1));
                    break;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let (op_a, op_b) = op_pos?;
    let lhs = cond_str[..op_a].trim();
    let op = &cond_str[op_a..op_b];
    let rhs = cond_str[op_b..].trim();
    // Require lhs to look like a function call `ident(...)`
    if !lhs.ends_with(')') || !lhs.contains('(') || lhs.contains('=') {
        return None;
    }
    // Indentation of the `if` line
    let line_start = body_after_decls[..if_start].rfind('\n').map_or(0, |p| p + 1);
    let indent = &body_after_decls[line_start..if_start];
    let mut out = String::with_capacity(body_after_decls.len() + 64);
    out.push_str(&body_after_decls[..if_start]);
    out.push_str(&format!("{COND_LOCAL} = {lhs};\n{indent}if ({COND_LOCAL} {op} {rhs})"));
    out.extend(chars[close + 1..].iter());
    Some(out)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body_text: String = source[part.opening + 1..part.end].iter().collect();
    let lines: Vec<&str> = body_text.split('\n').collect();

    // Parse leading local declaration lines (skipping blank lines and multi-line struct/union decls).
    let mut decls: Vec<DeclLine> = vec![];
    let mut last_decl_line = 0usize;
    let mut idx = 0usize;
    while idx < lines.len() {
        let line = lines[idx];
        let trimmed = line.trim();
        if trimmed.is_empty() {
            idx += 1;
            continue;
        }
        if (trimmed.starts_with("struct ")
            || trimmed.starts_with("struct{")
            || trimmed.starts_with("union ")
            || trimmed.starts_with("union{"))
            && trimmed.contains('{')
        {
            let start_idx = idx;
            let mut depth = 0i32;
            let mut end_idx = None;
            while idx < lines.len() {
                for ch in lines[idx].chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
                if depth == 0 && lines[idx].trim_end().ends_with(';') {
                    end_idx = Some(idx);
                    break;
                }
                idx += 1;
            }
            let Some(e) = end_idx else { break };
            let raw = lines[start_idx..=e].join("\n");
            let indent: String = lines[start_idx]
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            // If this is a frame struct with a hex-offset field like `fA0`, preserve its sp offset.
            let field_off_re = re(r"\bf([0-9A-Fa-f]{2,3})\s*(?:\[|;)");
            let raw_chars = cs(&raw);
            let sp_off = finditer(&field_off_re, &raw_chars, 0, raw_chars.len())
                .into_iter()
                .filter_map(|m| usize::from_str_radix(&text(&raw_chars, m[2].unwrap(), m[3].unwrap()), 16).ok())
                .min();
            decls.push(DeclLine {
                line_idx: start_idx,
                indent,
                raw,
                sp_name: None,
                sp_off,
                elem_ty: None,
                byte_size: Some(4),
                is_array: false,
                var_name: None,
            });
            last_decl_line = e;
            idx = e + 1;
            continue;
        }
        if let Some(d) = parse_decl_line(idx, line) {
            last_decl_line = idx;
            decls.push(d);
            idx += 1;
        } else {
            break;
        }
    }
    if decls.len() < 2 {
        return vec![];
    }

    // Find a split or tail-overlapped 4x4 matrix:
    // - Base `spLO`: 32..60-byte array (`char spLO[0x28..0x3C]` or `f32 spLO[12]`) OR 64-byte `f32 spLO[16]`.
    // - Tail locals: one or more float locals (scalars or arrays) whose byte ranges all lie in
    //   `[LO + 0x30, LO + 0x40)` with at least one starting at `LO + 0x30` and total tail bytes 8..=16.
    let mut found: Option<(usize, Vec<usize>)> = None;
    for (i, d_lo) in decls.iter().enumerate() {
        let (Some(lo), Some(bsz_lo)) = (d_lo.sp_off, d_lo.byte_size) else { continue };
        let base_is_float = d_lo.elem_ty.as_deref().map(is_float_ty).unwrap_or(false);
        if !((0x20..0x40).contains(&bsz_lo) || (bsz_lo == 0x40 && base_is_float && d_lo.is_array)) {
            continue;
        }
        let mut tails: Vec<usize> = vec![];
        let mut has_row3_start = false;
        let mut total_tail_bytes = 0usize;
        for (j, d_hi) in decls.iter().enumerate() {
            if i == j {
                continue;
            }
            let (Some(hi), Some(bsz_hi), Some(ty_hi)) = (d_hi.sp_off, d_hi.byte_size, d_hi.elem_ty.as_deref()) else {
                continue;
            };
            if hi >= lo + 0x30
                && hi + bsz_hi <= lo + 0x40
                && (hi - (lo + 0x30)) % 4 == 0
                && bsz_hi % 4 == 0
                && is_float_ty(ty_hi)
            {
                if hi == lo + 0x30 {
                    has_row3_start = true;
                }
                total_tail_bytes += bsz_hi;
                tails.push(j);
            }
        }
        if !tails.is_empty() && has_row3_start && (0x08..=0x10).contains(&total_tail_bytes) {
            found = Some((i, tails));
            break;
        }
    }
    let Some((lo_idx, tail_idxs)) = found else { return vec![] };

    let base_name = decls[lo_idx].sp_name.clone().unwrap();
    let base_off = decls[lo_idx].sp_off.unwrap();
    let base_indent = decls[lo_idx].indent.clone();
    let base_is_float = decls[lo_idx].elem_ty.as_deref().map(is_float_ty).unwrap_or(false);
    let base_is_word_int = decls[lo_idx].elem_ty.as_deref().map(is_word_int_ty).unwrap_or(false);
    let flat_1d = base_is_float || base_is_word_int;
    let merged_decl = if flat_1d {
        format!("{base_indent}f32 {base_name}[16];")
    } else {
        format!("{base_indent}f32 {base_name}[4][4];")
    };

    // Collect remaining declarations (dropping all `tail_idxs`, replacing `lo_idx` with `f32 spLO[4][4];` or `f32 spLO[16];`).
    // Keep non-spXX declarations anchored to the spXX declaration that follows them (or at the top/bottom).
    // Specifically: sort all `spXX` declarations descending by `sp_off`, and place each non-spXX
    // declaration directly before the same `spXX` offset it originally preceded (or at the top if before all).
    let mut sp_items: Vec<(usize, usize, String)> = vec![];
    // (anchor_sp_off, byte_size, raw_line, elem_ty, var_name)
    let mut anchored_scalars: Vec<(Option<usize>, usize, String, Option<String>, Option<String>)> = vec![];
    for (idx, d) in decls.iter().enumerate() {
        if tail_idxs.contains(&idx) {
            continue;
        }
        if idx == lo_idx {
            sp_items.push((base_off, 0x40, merged_decl.clone()));
        } else if let Some(off) = d.sp_off {
            sp_items.push((off, d.byte_size.unwrap_or(4), d.raw.clone()));
        } else {
            // Find the next `spXX` declaration after `idx` (excluding `tail_idxs`).
            let next_sp = decls[idx + 1..]
                .iter()
                .enumerate()
                .find_map(|(k, nd)| {
                    if tail_idxs.contains(&(idx + 1 + k)) {
                        None
                    } else {
                        nd.sp_off
                    }
                });
            anchored_scalars.push((
                next_sp,
                d.byte_size.unwrap_or(4),
                d.raw.clone(),
                d.elem_ty.clone(),
                d.var_name.clone(),
            ));
        }
    }
    sp_items.sort_by(|a, b| b.0.cmp(&a.0));

    // Check if there is a 4-byte gap right above `base_off + 0x40` (i.e. next higher `spXX` is at `base_off + 0x44`).
    let next_higher = sp_items
        .iter()
        .filter(|(off, _, _)| *off > base_off)
        .map(|(off, _, _)| *off)
        .min();
    let has_4byte_gap = next_higher == Some(base_off + 0x44);

    let rest_after_decls = if last_decl_line + 1 < lines.len() {
        lines[last_decl_line + 1..].join("\n")
    } else {
        String::new()
    };
    let mut punned_calls: Vec<(String, usize)> = vec![];
    let mut rest_rewritten = rest_after_decls;
    for &ti in &tail_idxs {
        let tname = decls[ti].sp_name.as_deref().unwrap();
        let toff = decls[ti].sp_off.unwrap();
        let delta = (toff - (base_off + 0x30)) / 4;
        rest_rewritten = replace_tail_uses(
            &rest_rewritten,
            tname,
            decls[ti].is_array,
            delta,
            &base_name,
            flat_1d,
            &mut punned_calls,
        );
    }

    let gap_before = |prev_off: Option<usize>, off: usize, bsz: usize, insert_cond_local: bool| -> usize {
        let Some(p_off) = prev_off else { return 0 };
        let end = off + bsz;
        if p_off <= end {
            return 0;
        }
        let anchored_bytes: usize = anchored_scalars
            .iter()
            .filter(|(a, _, _, _, _)| *a == Some(off))
            .map(|(_, sz, _, _, _)| *sz)
            .sum();
        let cond_bytes = if insert_cond_local && off == base_off { 4 } else { 0 };
        let rem = (p_off - end).saturating_sub(anchored_bytes + cond_bytes);
        if rem > 0 && rem % 4 == 0 && rem <= 0x20 {
            rem
        } else {
            0
        }
    };

    let has_extra_gap = {
        let mut prev_off: Option<usize> = None;
        let mut found = false;
        for (off, bsz, _) in &sp_items {
            let g = gap_before(prev_off, *off, *bsz, has_4byte_gap);
            if g > 0 {
                found = true;
                break;
            }
            prev_off = Some(*off);
        }
        found
    };

    let top_sp_off = sp_items.first().map(|(off, _, _)| *off);
    let has_leading_scalars = top_sp_off
        .map(|top| anchored_scalars.iter().any(|(a, _, _, _, _)| *a == Some(top)))
        .unwrap_or(false);

    let build_decls = |insert_cond_local: bool, fill_gaps: bool, sp_first: bool, drop_var: Option<&str>| -> String {
        let mut out_lines: Vec<String> = vec![];
        let mut prev_off: Option<usize> = None;
        // Any scalars anchored to None (after all spXX) go at the end; scalars anchored to an spXX go right before it
        // unless `sp_first` sinks all non-spXX scalars below the spXX block.
        for (off, bsz, raw) in &sp_items {
            if !sp_first {
                for (anchor, _, sraw, _, vname) in &anchored_scalars {
                    if *anchor == Some(*off) && drop_var != vname.as_deref() {
                        out_lines.push(sraw.clone());
                    }
                }
            }
            if insert_cond_local && *off == base_off {
                out_lines.push(format!("{base_indent}s32 {COND_LOCAL};"));
            }
            if fill_gaps {
                let g = gap_before(prev_off, *off, *bsz, insert_cond_local);
                if g > 0 {
                    let pad_off = off + bsz;
                    let words = g / 4;
                    if words == 1 {
                        out_lines.push(format!("{base_indent}s32 __repair_pad_{pad_off:X};"));
                    } else {
                        out_lines.push(format!("{base_indent}s32 __repair_pad_{pad_off:X}[{words}];"));
                    }
                }
            }
            out_lines.push(raw.clone());
            prev_off = Some(*off);
        }
        for (anchor, _, sraw, _, vname) in &anchored_scalars {
            if (sp_first || anchor.is_none()) && drop_var != vname.as_deref() {
                out_lines.push(sraw.clone());
            }
        }
        out_lines.join("\n")
    };

    let raw_prefix: String = source[..part.opening + 1].iter().collect();
    let prefix_after_pun = update_prototypes_for_float_args(&raw_prefix, &punned_calls);
    let prefix = if base_is_word_int {
        update_prototypes_for_matrix_arg(&prefix_after_pun, &rest_rewritten, &base_name)
    } else {
        prefix_after_pun
    };
    let suffix: String = source[part.end..].iter().collect();

    let mut results: Vec<(Vec<char>, Vec<char>)> = vec![];

    // Variant 1: merged matrix + descending spXX order (without extra cond local or pads)
    let cand1 = format!("{prefix}\n{}\n{rest_rewritten}{suffix}", build_decls(false, false, false, None));
    let cand1_chars = cs(&cand1);
    if cand1_chars != source {
        results.push((cs(FAMILY), cand1_chars));
    }

    // Variant 1b: if non-spXX scalars precede the highest spXX local, sink them below all spXX locals so IDO
    // places the merged matrix at the top of the frame.
    if has_leading_scalars {
        let cand1b = format!("{prefix}\n{}\n{rest_rewritten}{suffix}", build_decls(false, false, true, None));
        let cand1b_chars = cs(&cand1b);
        if cand1b_chars != source && results.iter().all(|(_, r)| r != &cand1b_chars) {
            results.push((cs(FAMILY), cand1b_chars));
        }

        // Variant 1c: when sinking leading scalars, also try merging each non-overlapping same-type `temp_*`
        // scalar pair (reduces IDO's reserved scalar stack slots by 4 bytes -> can shrink the frame by 8 bytes).
        let mut merged_count = 0usize;
        for a in 0..anchored_scalars.len() {
            if merged_count >= 4 {
                break;
            }
            let (Some(ty_a), Some(name_a)) = (&anchored_scalars[a].3, &anchored_scalars[a].4) else {
                continue;
            };
            let Some(stem_a) = temp_stem(name_a) else { continue };
            for b in (a + 1)..anchored_scalars.len() {
                let (Some(ty_b), Some(name_b)) = (&anchored_scalars[b].3, &anchored_scalars[b].4) else {
                    continue;
                };
                if ty_a != ty_b || temp_stem(name_b) != Some(stem_a) {
                    continue;
                }
                if temps_non_overlapping(&rest_rewritten, name_a, name_b) {
                    let body_merged = replace_ident(&rest_rewritten, name_b, name_a);
                    let cand1c = format!(
                        "{prefix}\n{}\n{body_merged}{suffix}",
                        build_decls(false, false, true, Some(name_b.as_str()))
                    );
                    let cand1c_chars = cs(&cand1c);
                    if cand1c_chars != source && results.iter().all(|(_, r)| r != &cand1c_chars) {
                        results.push((cs(FAMILY), cand1c_chars));
                        merged_count += 1;
                    }
                    break;
                }
            }
        }
    }

    // Variant 2: if there is a 4-byte gap immediately above the matrix and a leading `if (call(...) <op> rhs)`,
    // stage the condition call into `s32 __repair_cond_ret;` placed right above the matrix.
    let staged_rest = if has_4byte_gap && !body_text.contains(COND_LOCAL) {
        stage_leading_if_call(&rest_rewritten)
    } else {
        None
    };
    if let Some(ref staged) = staged_rest {
        let cand2 = format!("{prefix}\n{}\n{staged}{suffix}", build_decls(true, false, false, None));
        let cand2_chars = cs(&cand2);
        if cand2_chars != source && results.iter().all(|(_, r)| r != &cand2_chars) {
            results.push((cs(FAMILY), cand2_chars));
        }
    }

    // Variant 3: fill remaining 4-byte-aligned gaps between consecutive `spXX` locals with `s32 __repair_pad_<hex>`.
    if has_extra_gap && !body_text.contains("__repair_pad_") {
        let (use_cond, body_for_pad) = match staged_rest {
            Some(ref staged) => (true, staged.as_str()),
            None => (false, rest_rewritten.as_str()),
        };
        let cand3 = format!("{prefix}\n{}\n{body_for_pad}{suffix}", build_decls(use_cond, true, false, None));
        let cand3_chars = cs(&cand3);
        if cand3_chars != source && results.iter().all(|(_, r)| r != &cand3_chars) {
            results.push((cs(FAMILY), cand3_chars));
        }
    }

    // Variant 4: sink any lower-offset `spXX` scalar local (`off < base_off`, with a gap below `base_off`)
    // that is exclusively used inside an inner `{ ... }` block into that block, optionally keeping 1 leading
    // scalar above the matrix and inlining a single-use `temp_*` local so IDO's frame and slot offsets match.
    let sinkable_sp: Vec<(usize, String, String)> = decls
        .iter()
        .enumerate()
        .filter_map(|(idx, d)| {
            if idx == lo_idx || tail_idxs.contains(&idx) || d.is_array {
                return None;
            }
            let off = d.sp_off?;
            let bsz = d.byte_size?;
            let name = d.sp_name.clone()?;
            if off + bsz < base_off {
                Some((off, name, d.raw.clone()))
            } else {
                None
            }
        })
        .collect();
    let mut sunk_body = rest_rewritten.clone();
    let mut sunk_offs: Vec<usize> = vec![];
    for (off, name, raw) in &sinkable_sp {
        if let Some((open_idx, inner_indent)) = find_innermost_block_for_ident(&sunk_body, name) {
            sunk_body = insert_decl_in_block(&sunk_body, open_idx, &inner_indent, raw);
            sunk_offs.push(*off);
        }
    }
    if !sunk_offs.is_empty() {
        let first_orig_sp_off = decls.iter().enumerate().find_map(|(idx, d)| {
            if tail_idxs.contains(&idx) {
                None
            } else {
                d.sp_off
            }
        });
        let build_sunk_decls = |keep_leading: usize, drop_var: Option<&str>| -> String {
            let mut out_lines: Vec<String> = vec![];
            let mut kept = 0usize;
            for (off, _, raw) in &sp_items {
                if sunk_offs.contains(off) {
                    continue;
                }
                if top_sp_off == Some(*off) {
                    for (anchor, _, sraw, _, vname) in &anchored_scalars {
                        if first_orig_sp_off.is_some()
                            && *anchor == first_orig_sp_off
                            && drop_var != vname.as_deref()
                            && kept < keep_leading
                        {
                            out_lines.push(sraw.clone());
                            kept += 1;
                        }
                    }
                }
                out_lines.push(raw.clone());
            }
            let mut skipped = 0usize;
            for (anchor, _, sraw, _, vname) in &anchored_scalars {
                if drop_var == vname.as_deref() {
                    continue;
                }
                if first_orig_sp_off.is_some() && *anchor == first_orig_sp_off && skipped < keep_leading {
                    skipped += 1;
                    continue;
                }
                out_lines.push(sraw.clone());
            }
            out_lines.join("\n")
        };

        let leading_count = first_orig_sp_off
            .map(|first| anchored_scalars.iter().filter(|(a, _, _, _, _)| *a == Some(first)).count())
            .unwrap_or(0);
        let keep_options: Vec<usize> = if leading_count >= 2 { vec![1, 0] } else { vec![leading_count] };
        for keep in keep_options {
            let cand_sunk = format!("{prefix}\n{}\n{sunk_body}{suffix}", build_sunk_decls(keep, None));
            let cand_sunk_chars = cs(&cand_sunk);
            if cand_sunk_chars != source && results.iter().all(|(_, r)| r != &cand_sunk_chars) {
                results.push((cs(FAMILY), cand_sunk_chars));
            }
            // Also try inlining each single-use `temp_*` local (drops 1 scalar slot -> shrinks IDO frame).
            let mut inlined_count = 0usize;
            for (_, _, _, _, vname) in &anchored_scalars {
                if inlined_count >= 4 {
                    break;
                }
                let Some(vname) = vname.as_deref() else { continue };
                if !vname.starts_with("temp_") {
                    continue;
                }
                if let Some(inlined_body) = inline_single_use_temp(&sunk_body, vname) {
                    let cand_inl = format!(
                        "{prefix}\n{}\n{inlined_body}{suffix}",
                        build_sunk_decls(keep, Some(vname))
                    );
                    let cand_inl_chars = cs(&cand_inl);
                    if cand_inl_chars != source && results.iter().all(|(_, r)| r != &cand_inl_chars) {
                        results.push((cs(FAMILY), cand_inl_chars));
                        inlined_count += 1;
                    }
                }
            }
        }
    }

    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_stack_matrix_merge.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .iter()
            .map(|v| v.1.iter().collect())
            .collect()
    }

    const SAMPLE: &str = "\
void f(void *arg0) {
    f32 sp98[2];
    f32 sp90[2];
    char spA0[0x8];
    f32 sp7C[3];
    char sp4C[0x30];
    unsigned temp_v0;
    f32 sp3C[3];

    if (g(arg0, spA0, sp98, sp90) > 0) {
        h(arg0, sp4C);
        sp3C[2] = sp7C[0];
        sp3C[1] = sp7C[1];
        sp3C[0] = sp7C[2];
        id(sp4C);
        sp7C[0] = sp3C[2];
        sp7C[1] = sp3C[1];
        sp7C[2] = sp3C[0];
    }
}
";

    #[test]
    fn merges_split_matrix_sorts_sp_decls_and_stages_gap_cond_local() {
        let v = all(SAMPLE, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        // First child: merged matrix + descending spXX order, keeping temp_v0 before sp3C
        assert!(v[0].contains("    char spA0[0x8];\n    f32 sp98[2];\n    f32 sp90[2];\n    f32 sp4C[4][4];\n    unsigned temp_v0;\n    f32 sp3C[3];"), "{}", v[0]);
        assert!(v[0].contains("sp3C[2] = sp4C[3][0];"), "{}", v[0]);
        assert!(v[0].contains("sp4C[3][2] = sp3C[0];"), "{}", v[0]);
        assert!(!v[0].contains("sp7C"), "{}", v[0]);
        // Second child: also fills the 0x8C gap with `s32 __repair_cond_ret;`
        assert!(v[1].contains("    f32 sp90[2];\n    s32 __repair_cond_ret;\n    f32 sp4C[4][4];"), "{}", v[1]);
        assert!(v[1].contains("    __repair_cond_ret = g(arg0, spA0, sp98, sp90);\n    if (__repair_cond_ret > 0) {"), "{}", v[1]);
    }

    #[test]
    fn merges_padded_matrix_base_and_fills_lower_sp_gap() {
        let src = "\
void f(void *arg0) {
    char sp68[0x38];
    u32 sp64;
    int sp60;
    int sp5C;
    f32 sp98[3];
    f32 sp44[3];

    if (g(arg0, &sp64, &sp60, &sp5C) > 0) {
        h(arg0, sp68);
        sp44[2] = sp98[0];
        sp44[1] = sp98[1];
        sp44[0] = sp98[2];
        id(sp68);
        sp98[0] = sp44[2];
        sp98[1] = sp44[1];
        sp98[2] = sp44[0];
    }
}
";
        let v = all(src, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("    f32 sp68[4][4];\n    u32 sp64;\n    int sp60;\n    int sp5C;\n    f32 sp44[3];"), "{}", v[0]);
        assert!(v[1].contains("    f32 sp68[4][4];\n    u32 sp64;\n    int sp60;\n    int sp5C;\n    s32 __repair_pad_50[3];\n    f32 sp44[3];"), "{}", v[1]);
        assert!(v[1].contains("sp44[2] = sp68[3][0];"), "{}", v[1]);
        assert!(v[1].contains("sp68[3][2] = sp44[0];"), "{}", v[1]);
        assert!(!v[1].contains("sp98"), "{}", v[1]);
    }

    #[test]
    fn merges_float_1d_split_matrix_and_sinks_leading_scalars() {
        let src = "\
void math_mtx4Identity(f32 *);
void f(u8 *arg0) {
    s32 var_t0;
    void *temp_v0;
    f32 sp58[3];
    f32 sp28[12];
    u8 *temp_v1_2;

    math_mtx4Identity(sp28);
    sp58[0] = *(f32 *)(arg0 + 0x7E8);
    sp58[1] = *(f32 *)(arg0 + 0x7EC);
    sp58[2] = *(f32 *)(arg0 + 0x7F0);
}
";
        let v = all(src, "f");
        assert_eq!(v.len(), 2, "{v:?}");
        // Flat 1D f32 sp28[16] keeps math_mtx4Identity(sp28) type-valid without a cast
        assert!(v[0].contains("    f32 sp28[16];"), "{}", v[0]);
        assert!(v[0].contains("    sp28[12] = *(f32 *)(arg0 + 0x7E8);"), "{}", v[0]);
        assert!(v[0].contains("    sp28[14] = *(f32 *)(arg0 + 0x7F0);"), "{}", v[0]);
        assert!(!v[0].contains("sp58"), "{}", v[0]);
        // Second child also sinks leading non-spXX scalars below sp28[16]
        assert!(v[1].contains("    f32 sp28[16];\n    s32 var_t0;\n    void *temp_v0;\n    u8 *temp_v1_2;"), "{}", v[1]);
    }

    #[test]
    fn merges_shrunk_matrix_after_leading_frame_struct() {
        let src = "\
void f(void *arg0_in) {
    struct {
        s32 fA0;
    } __repair_frame;
    void *arg0;
    f32 sp3C;
    f32 sp40;
    f32 sp44;
    s32 sp48;
    f32 sp90[2];
    f32 sp7C[3];
    f32 sp98[2];
    char sp4C[0x28];
    arg0 = arg0_in;

    if (g(arg0, &__repair_frame, sp98, sp90) > 0) {
        h(arg0, sp4C);
        sp44 = sp7C[0];
        sp40 = sp7C[1];
        sp3C = sp7C[2];
        id(sp4C);
        sp7C[0] = sp44;
        sp7C[1] = sp40;
        sp7C[2] = sp3C;
    }
}
";
        let v = all(src, "f");
        assert!(!v.is_empty(), "expected variants for shrunk char sp4C[0x28] after __repair_frame");
        assert!(v[0].contains("    f32 sp4C[4][4];"), "{}", v[0]);
        assert!(v[0].contains("sp44 = sp4C[3][0];"), "{}", v[0]);
        assert!(v[0].contains("sp4C[3][2] = sp3C;"), "{}", v[0]);
        assert!(!v[0].contains("sp7C"), "{}", v[0]);
    }

    #[test]
    fn folds_overlapping_matrix_tail_locals_bitpun_casts_and_duplicate_temps() {
        let src = "\
f32 get_height(s32, s32, s32);
s32 check_hit(s32, f32 *, f32 *);
void math_mtx4Identity(f32 *);

void f(u8 *arg0) {
    s32 temp_v0_3;
    s32 temp_v0_4;
    f32 spCC[2];
    f32 spC8;
    f32 sp98[16];
    f32 sp58[16];
    f32 sp4C[3];
    f32 temp_fv0;

    temp_fv0 = get_height(0, *(s32 *)&spC8, *(s32 *)spCC);
    if ((spCC[1] - temp_fv0) < 50.0f) {
        spCC[1] = temp_fv0 + 50.0f;
    }
    temp_v0_3 = check_hit(0, sp98, sp58);
    if (temp_v0_3 != 0) {
        temp_v0_4 = check_hit(1, sp98, sp58);
        if (temp_v0_4 != 0) {
            spCC[1] = 0.0f;
        }
    }
    sp4C[2] = spC8;
    sp4C[1] = spCC[0];
    sp4C[0] = spCC[1];
    math_mtx4Identity(sp98);
    spC8 = sp4C[2];
    spCC[0] = sp4C[1];
    spCC[1] = sp4C[0];
}
";
        let v = all(src, "f");
        assert!(v.len() >= 3, "expected at least 3 variants, got {}", v.len());
        let merged = v
            .iter()
            .find(|c| c.contains("    f32 sp98[16];\n    f32 sp58[16];\n    f32 sp4C[3];\n    s32 temp_v0_3;\n    f32 temp_fv0;"))
            .expect("expected sp-first + merged temp_v0_3/temp_v0_4 variant");
        assert!(merged.contains("f32 get_height(s32, f32, f32);"), "{merged}");
        assert!(merged.contains("get_height(0, sp98[12], sp98[13]);"), "{merged}");
        assert!(merged.contains("sp98[14] = temp_fv0 + 50.0f;"), "{merged}");
        assert!(merged.contains("sp4C[2] = sp98[12];"), "{merged}");
        assert!(merged.contains("sp4C[1] = sp98[13];"), "{merged}");
        assert!(merged.contains("sp4C[0] = sp98[14];"), "{merged}");
        assert!(!merged.contains("spC8"), "{merged}");
        assert!(!merged.contains("spCC"), "{merged}");
        assert!(!merged.contains("temp_v0_4"), "{merged}");
    }

    #[test]
    fn merges_volatile_float_tail_sinks_inner_sp_scalar_and_inlines_single_use_temp() {
        let src = "\
extern char D_803291C4[];
extern char D_803291D4[];
extern char D_803291E4[];
f32 func_8022ADA8(f32, f32);
void func_8022EE60(s32, s32, s32 *);
void func_802AF1D4(s32, s32, s32, s32 *, s32, s32);
s32 func_802AEFA8(s32);
void math_mtx4Identity(void *);

void func_802FD4E4(u8 *arg0) {
    s32 var_s1;
    s32 temp_s0;
    s32 *sp68;
    volatile f32 spAC;
    volatile f32 spB0;
    s32 sp7C[12];
    f32 *temp_s4;
    s32 *temp_v1;
    s32 *temp_v0;

    var_s1 = 0;
    do {
        temp_s0 = var_s1 * 4;
        if (((u8 *) (arg0 + 0x8000) + var_s1 * 1)[0x1B1C] == 0) {
            f32 *temp_s3;
            temp_v1 = *(s32 **)(arg0 + temp_s0 + 0x9B0C);
            temp_v0 = *(s32 **)((s8 *)temp_v1 + 0x1A0);
            temp_s3 = (f32 *)(temp_s0 + D_803291D4);
            temp_s4 = (f32 *)(temp_s0 + D_803291E4);
            (*(void (**)(void *, void *))((s8 *)temp_v0 + 0x64))((s8 *)(*(s32 **)(arg0 + temp_s0 + 0x9B0C)) + *(s16 *)((s8 *)temp_v0 + 0x60), sp7C);
            if (func_8022ADA8(*temp_s3 - spAC, *((f32 *)(temp_s0 + D_803291E4)) - spB0) < 125.0f) {
                ((u8 *) (arg0 + 0x8000) + var_s1 * 1)[0x1B1C] = 1;
                func_8022EE60(func_802AEFA8(*(s32 *)(arg0 + 0x14)), *(s32 *)(temp_s0 + D_803291C4), &sp68);
                math_mtx4Identity(sp7C);
                spAC = *temp_s3;
                spB0 = *temp_s4;
                func_802AF1D4(*(s32 *)(arg0 + 0x14), *sp68, 0, sp7C, 5, 1);
            }
        }
        var_s1 += 1;
    } while (var_s1 != 4);
}
";
        let v = all(src, "func_802FD4E4");
        let matched = v
            .iter()
            .find(|c| {
                c.contains("    s32 var_s1;\n    f32 sp7C[16];\n    s32 temp_s0;\n    s32 *temp_v1;\n    s32 *temp_v0;")
                    && c.contains("                s32 *sp68;\n")
                    && !c.contains("temp_s4")
            })
            .expect("expected merged volatile-tail + inner-sunk sp68 + inlined temp_s4 variant");
        assert!(matched.contains("void func_802AF1D4(s32, s32, s32, f32 *, s32, s32);"), "{matched}");
        assert!(matched.contains("*temp_s3 - sp7C[12]"), "{matched}");
        assert!(matched.contains("- sp7C[13]) < 125.0f"), "{matched}");
        assert!(matched.contains("sp7C[12] = *temp_s3;"), "{matched}");
        assert!(matched.contains("sp7C[13] = *(f32 *)(temp_s0 + D_803291E4);"), "{matched}");
        assert!(!matched.contains("spAC"), "{matched}");
        assert!(!matched.contains("spB0"), "{matched}");
    }

    #[test]
    fn skips_when_offsets_do_not_form_split_4x4_matrix() {
        let src = "\
void f(void) {
    char sp4C[0x30];
    f32 sp80[3];
    sp80[0] = 1.0f;
}
";
        assert!(all(src, "f").is_empty());
    }
}
