//! Rust-only repair: retype a raw global pool base (`extern s32 gPool[];`, `extern s32 gPool;`,
//! or `extern u8 *gPool;`) accessed via strided byte-offset arithmetic
//! (`*(T *)((u8 *)(gPool[0] + idx * STRIDE) + OFF)` or `*(T *)(gPool + idx * STRIDE + OFF)`)
//! into a typed struct pointer `extern PoolRecord *gPool;` indexed as `gPool[idx].f<OFF>`.
//!
//! Why (IDO 7.1 `-O2 -mips2`, measured): on a function taking a `u8` index parameter that asserts
//! `idx < gCount` before returning `gPool[idx].field`, raw byte-offset arithmetic causes IDO to
//! CSE the `int`-promoted index across the call and drop the `u8` parameter spill (`sb`/`lbu`
//! in the caller arg home) or bloat the frame by 8 bytes when a `u8` copy local is added.
//! Retyping the global pool to a `STRIDE`-byte struct pointer reproduces both the `0x20` frame
//! and the dual `sw`/`sb` + `lw`/`lbu` spills across `fault_assert`, taking `func_80201880`
//! in an N64 game from 129 (best) / 175 (plain) directly to 0.

use super::csource::{blank, find};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "global_pool_ptr_struct",
    families: &["global_pool_ptr_struct"],
    needs: &["source", "name"],
    order: 185,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "global_pool_ptr_struct";

fn size_of(t: &str) -> Option<i64> {
    Some(match t.trim() {
        "s8" | "u8" | "char" => 1,
        "s16" | "u16" | "short" => 2,
        "s32" | "u32" | "f32" | "int" | "float" => 4,
        _ => return None,
    })
}

fn parse_num(t: &str) -> Option<i64> {
    let t = t.trim();
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn fresh_record_name(source: &[char]) -> String {
    let text: String = source.iter().collect();
    (0..)
        .map(|n| {
            if n == 0 {
                "PoolRecord".to_string()
            } else {
                format!("PoolRecord{n}")
            }
        })
        .find(|cand| !text.contains(cand.as_str()))
        .unwrap()
}

fn count_ident_occurrences(text: &str, ident: &str) -> usize {
    let mut count = 0;
    let mut pos = 0;
    while let Some(rel) = text[pos..].find(ident) {
        let abs = pos + rel;
        let before_ok = abs == 0
            || !text[..abs]
                .chars()
                .next_back()
                .map_or(false, is_ident_char);
        let end = abs + ident.len();
        let after_ok = end >= text.len()
            || !text[end..].chars().next().map_or(false, is_ident_char);
        if before_ok && after_ok {
            count += 1;
        }
        pos = abs + ident.len();
    }
    count
}

fn replace_ident_whole(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut pos = 0;
    while let Some(rel) = text[pos..].find(from) {
        let abs = pos + rel;
        let before_ok = abs == 0
            || !text[..abs]
                .chars()
                .next_back()
                .map_or(false, is_ident_char);
        let end = abs + from.len();
        let after_ok = end >= text.len()
            || !text[end..].chars().next().map_or(false, is_ident_char);
        if before_ok && after_ok {
            out.push_str(&text[pos..abs]);
            out.push_str(to);
        } else {
            out.push_str(&text[pos..end]);
        }
        pos = end;
    }
    out.push_str(&text[pos..]);
    out
}

struct ExternDecl {
    start: usize,
    end: usize,
    sym: String,
    is_ptr: bool,
}

struct Access {
    start: usize,
    end: usize,
    ty: String,
    sym: String,
    index: String,
    stride: i64,
    offset: i64,
}

struct ElemAddr {
    start: usize,
    end: usize,
    sym: String,
    index: String,
    stride: i64,
}

fn merge_field_type(existing: &str, incoming: &str) -> Option<String> {
    if existing == incoming {
        return Some(existing.to_string());
    }
    let is_byte = |t: &str| matches!(t, "u8" | "s8" | "char");
    let is_half = |t: &str| matches!(t, "u16" | "s16" | "short");
    let is_word = |t: &str| matches!(t, "u32" | "s32" | "int");
    if is_byte(existing) && is_byte(incoming) {
        Some("u8".to_string())
    } else if is_half(existing) && is_half(incoming) {
        Some("u16".to_string())
    } else if is_word(existing) && is_word(incoming) {
        Some("u32".to_string())
    } else {
        None
    }
}

fn find_externs(source: &[char], masked: &[char], limit: usize) -> Vec<ExternDecl> {
    let rx = re(
        r"extern[ \t]+(?:s32|u32|int|s8|u8|char|void)[ \t]*(\*[ \t]*)?([A-Za-z_]\w*)[ \t]*(?:\[[ \t]*\])?[ \t]*;",
    );
    let mut out = Vec::new();
    for m in finditer(&rx, masked, 0, limit) {
        let is_ptr = m.get(2).and_then(|x| *x).is_some();
        let sym: String = group(source, &m, 2).iter().collect();
        out.push(ExternDecl {
            start: m[0].unwrap(),
            end: m[1].unwrap(),
            sym,
            is_ptr,
        });
    }
    out
}

fn find_elem_addrs(
    source: &[char],
    masked: &[char],
    body: usize,
    fe: usize,
    accesses: &[Access],
) -> Vec<ElemAddr> {
    // Matches bare element-address expressions not inside a deref access:
    //   gPool + idx * STRIDE
    //   (char *)gPool + idx * STRIDE
    //   gPool[0] + idx * STRIDE
    let rx = re(concat!(
        r"(?:\([ \t]*(?:u8|s8|char|void)[ \t]*\*[ \t]*\)[ \t]*)?",
        r"([A-Za-z_]\w*)(?:[ \t]*\[[ \t]*0[ \t]*\])?",
        r"[ \t]*\+[ \t]*(?:\([ \t]*)?([A-Za-z_]\w*)[ \t]*\*[ \t]*(0x[0-9A-Fa-f]+|\d+)(?:[ \t]*\))?",
    ));
    let mut out = Vec::new();
    for m in finditer(&rx, masked, body, fe) {
        let start = m[0].unwrap();
        let mut end = m[1].unwrap();
        // Trim back any unmatched trailing `)` (e.g. from an enclosing call `f(gPool + idx * 180)`).
        let mut opens = 0i32;
        let mut closes = 0i32;
        for &ch in &masked[start..end] {
            if ch == '(' {
                opens += 1;
            } else if ch == ')' {
                closes += 1;
            }
        }
        while closes > opens && end > start {
            end -= 1;
            if masked[end] == ')' {
                closes -= 1;
            }
        }
        if opens != closes {
            continue;
        }
        if accesses.iter().any(|a| a.start <= start && end <= a.end) {
            continue;
        }
        // Reject if immediately followed by `+` or `-` (part of a larger offset expression).
        let next_non_ws = masked[end..fe].iter().find(|c| !c.is_ascii_whitespace());
        if matches!(next_non_ws, Some('+') | Some('-')) {
            continue;
        }
        let sym: String = group(source, &m, 1).iter().collect();
        let index: String = group(source, &m, 2).iter().collect();
        let Some(stride) = parse_num(&group(source, &m, 3).iter().collect::<String>()) else {
            continue;
        };
        out.push(ElemAddr {
            start,
            end,
            sym,
            index,
            stride,
        });
    }
    out
}

fn find_accesses(source: &[char], masked: &[char], body: usize, fe: usize) -> Vec<Access> {
    // Matches:
    //   *(T *)((u8 *)(SYM[0] + IDX * STRIDE) + OFF)
    //   *(T *)((u8 *)(SYM + IDX * STRIDE) + OFF)
    //   *(T *)((u8 *)SYM + (IDX * STRIDE + OFF))
    //   *(T *)(SYM[0] + IDX * STRIDE + OFF)
    //   *(T *)(SYM + IDX * STRIDE + OFF)
    //   *(T *)((u8 *)SYM + IDX * STRIDE + OFF)
    let rx = re(concat!(
        r"\*[ \t]*\([ \t]*(s8|u8|char|s16|u16|short|s32|u32|f32|int|float)[ \t]*\*[ \t]*\)[ \t]*\(",
        r"[ \t]*(?:\([ \t]*(?:u8|s8|char)[ \t]*\*[ \t]*\)[ \t]*)?",
        r"(?:\([ \t]*)?",
        r"([A-Za-z_]\w*)(?:[ \t]*\[[ \t]*0[ \t]*\])?",
        r"[ \t]*\+[ \t]*(?:\([ \t]*)?([A-Za-z_]\w*)[ \t]*\*[ \t]*(0x[0-9A-Fa-f]+|\d+)(?:[ \t]*\))?",
        r"(?:[ \t]*\))?",
        r"[ \t]*\+[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*(?:\)[ \t]*)?\)",
    ));
    let mut out = Vec::new();
    for m in finditer(&rx, masked, body, fe) {
        let start = m[0].unwrap();
        let mut end = m[1].unwrap();
        // If the optional trailing `)` consumed an enclosing `)` (e.g. `if (*(u8 *)(...))`),
        // trim back to balanced parentheses.
        let mut opens = 0i32;
        let mut closes = 0i32;
        for &ch in &masked[start..end] {
            if ch == '(' {
                opens += 1;
            } else if ch == ')' {
                closes += 1;
            }
        }
        while closes > opens && end > start {
            end -= 1;
            if masked[end] == ')' {
                closes -= 1;
            }
        }
        if opens != closes {
            continue;
        }
        let ty: String = group(source, &m, 1).iter().collect();
        let sym: String = group(source, &m, 2).iter().collect();
        let index: String = group(source, &m, 3).iter().collect();
        let (Some(stride), Some(offset)) = (
            parse_num(&group(source, &m, 4).iter().collect::<String>()),
            parse_num(&group(source, &m, 5).iter().collect::<String>()),
        ) else {
            continue;
        };
        out.push(Access {
            start,
            end,
            ty,
            sym,
            index,
            stride,
            offset,
        });
    }
    out
}

/// Strip search scaffolding around a single narrow parameter copy inside a function:
/// - unused `volatile <ty> <var>;` declarations
/// - empty `{ }` blocks
/// - `do { <local> = <param>; } while (0);` or `<local> = <param>;` where `<local>` is only
///   assigned once from a parameter and never address-taken
/// - secondary `s32 <temp>; <temp> = 0; <temp> = <local>;` copy chains
fn strip_param_copy_scaffold(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let (fs, fe) = find(source, name)?;
    let masked = blank(source);
    let body = (fs..fe).find(|&k| masked[k] == '{')?;

    let header_str: String = source[fs..body].iter().collect();
    let p_open = header_str.find('(')?;
    let p_close = header_str.rfind(')')?;
    let params_str = &header_str[p_open + 1..p_close];
    let mut param_names: Vec<String> = Vec::new();
    for part in params_str.split(',') {
        let part = part.trim();
        if part.is_empty() || part == "void" {
            continue;
        }
        if let Some(tok) = part.split(|c: char| !is_ident_char(c)).rfind(|s| !s.is_empty()) {
            param_names.push(tok.to_string());
        }
    }
    if param_names.is_empty() {
        return None;
    }

    let body_orig: String = source[body..fe].iter().collect();
    let mut body_text = body_orig.clone();
    let mut changed = false;

    // 1. Remove unused `volatile <ty> <v>;` declarations.
    let mut lines: Vec<String> = body_text.lines().map(|l| l.to_string()).collect();
    let full_body = body_text.clone();
    let mut kept_lines = Vec::with_capacity(lines.len());
    for line in lines.drain(..) {
        let trimmed = line.trim();
        if trimmed == "{ }" || trimmed == "{}" {
            changed = true;
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("volatile ") {
            if let Some(semi) = rest.strip_suffix(';') {
                let parts: Vec<&str> = semi.split_whitespace().collect();
                if parts.len() == 2 && parts[1].chars().all(is_ident_char) {
                    let var = parts[1];
                    if count_ident_occurrences(&full_body, var) == 1 {
                        changed = true;
                        continue;
                    }
                }
            }
        }
        kept_lines.push(line);
    }
    body_text = kept_lines.join("\n");

    // 2. Unwrap `do { <lhs> = <rhs>; } while (0);` -> `<lhs> = <rhs>;`.
    let mut new_lines = Vec::new();
    for line in body_text.lines() {
        let t = line.trim();
        if let Some(inner) = t
            .strip_prefix("do {")
            .and_then(|r| r.strip_suffix("} while (0);"))
        {
            let inner = inner.trim();
            if inner.ends_with(';') && !inner[..inner.len() - 1].contains(';') {
                new_lines.push(format!("  {inner}"));
                changed = true;
                continue;
            }
        }
        new_lines.push(line.to_string());
    }
    body_text = new_lines.join("\n");

    // 3. Iteratively inline single-assignment copies `<local> = <target>;` (allowing a preceding
    //    dead `<local> = 0;`) where `<target>` is a parameter.
    for _ in 0..3 {
        let mut did_inline = false;
        let current_lines: Vec<String> = body_text.lines().map(|l| l.to_string()).collect();
        let mut decl_vars: Vec<(usize, String)> = Vec::new();
        for (idx, line) in current_lines.iter().enumerate() {
            let t = line.trim();
            if let Some(semi) = t.strip_suffix(';') {
                let parts: Vec<&str> = semi.split_whitespace().collect();
                if parts.len() == 2
                    && matches!(
                        parts[0],
                        "u8" | "s8" | "u16" | "s16" | "s32" | "u32" | "int"
                    )
                    && parts[1].chars().all(is_ident_char)
                    && !param_names.iter().any(|p| p == parts[1])
                {
                    decl_vars.push((idx, parts[1].to_string()));
                }
            }
        }
        for (decl_idx, var) in decl_vars {
            if body_text.contains(&format!("&{var}")) {
                continue;
            }
            // Find all assignments to `var`.
            let mut assign_lines: Vec<(usize, String)> = Vec::new();
            let mut bad_write = false;
            for (i, line) in current_lines.iter().enumerate() {
                let t = line.trim();
                if i == decl_idx {
                    continue;
                }
                if let Some(rhs) = t
                    .strip_prefix(&format!("{var} = "))
                    .and_then(|r| r.strip_suffix(';'))
                {
                    assign_lines.push((i, rhs.trim().to_string()));
                } else if t.contains(&format!("{var}++"))
                    || t.contains(&format!("{var}--"))
                    || t.contains(&format!("{var} +="))
                    || t.contains(&format!("{var} -="))
                    || t.contains(&format!("{var}="))
                {
                    bad_write = true;
                    break;
                }
            }
            if bad_write || assign_lines.is_empty() || assign_lines.len() > 2 {
                continue;
            }
            let target_param = if assign_lines.len() == 1 {
                if param_names.iter().any(|p| p == &assign_lines[0].1) {
                    Some(assign_lines[0].1.clone())
                } else {
                    None
                }
            } else if assign_lines[0].1 == "0"
                && param_names.iter().any(|p| p == &assign_lines[1].1)
            {
                Some(assign_lines[1].1.clone())
            } else {
                None
            };
            let Some(param) = target_param else {
                continue;
            };
            let drop_indices: Vec<usize> = std::iter::once(decl_idx)
                .chain(assign_lines.iter().map(|(i, _)| *i))
                .collect();
            let mut rebuilt = Vec::with_capacity(current_lines.len());
            for (i, line) in current_lines.iter().enumerate() {
                if drop_indices.contains(&i) {
                    continue;
                }
                rebuilt.push(replace_ident_whole(line, &var, &param));
            }
            body_text = rebuilt.join("\n");
            changed = true;
            did_inline = true;
            break;
        }
        if !did_inline {
            break;
        }
    }

    if !changed || body_text == body_orig {
        return None;
    }
    let mut next = source.to_vec();
    next.splice(body..fe, body_text.chars());
    Some(next)
}

/// Drop an unused `pad` local, unwrap a `do { ... } while (0);` fence, and drop a stray
/// trailing `idx * STRIDE` argument on a call (m2c artifact when the pool offset is spilled
/// in `$a2` across a call).
fn strip_stray_stride_arg_and_pad(
    source: &[char],
    name: &[char],
    indices: &[String],
    stride: i64,
) -> Option<Vec<char>> {
    let (fs, fe) = find(source, name)?;
    let masked = blank(source);
    let body = (fs..fe).find(|&k| masked[k] == '{')?;
    let body_orig: String = source[body..fe].iter().collect();
    let mut body_text = body_orig.clone();
    let mut changed = false;

    // 1. Remove unused `s32 pad;` / `u32 pad;` / `s32 padN;` declarations.
    let full_body = body_text.clone();
    let mut kept = Vec::new();
    for line in body_text.lines() {
        let t = line.trim();
        if let Some(semi) = t.strip_suffix(';') {
            let parts: Vec<&str> = semi.split_whitespace().collect();
            if parts.len() == 2
                && matches!(parts[0], "s32" | "u32" | "int")
                && parts[1].starts_with("pad")
                && parts[1].chars().all(is_ident_char)
                && count_ident_occurrences(&full_body, parts[1]) == 1
            {
                changed = true;
                continue;
            }
        }
        kept.push(line.to_string());
    }
    body_text = kept.join("\n");

    // 2. Unwrap `do { if (...) { ... } } while (0);` wrapper lines.
    if body_text.contains("do { if (") && body_text.contains("} } while (0);") {
        let next_text = body_text
            .replacen("do { if (", "if (", 1)
            .replacen("} } while (0);", "}", 1);
        if next_text != body_text {
            body_text = next_text;
            changed = true;
        }
    }

    // 3. Drop a trailing `, <idx> * <stride>` argument in a call expression.
    let call_rx = re(r",[ \t]*([A-Za-z_]\w*)[ \t]*\*[ \t]*(0x[0-9A-Fa-f]+|\d+)[ \t]*\)");
    let body_chars: Vec<char> = body_text.chars().collect();
    let body_masked = blank(&body_chars);
    let mut edits: Vec<(usize, usize)> = Vec::new();
    for m in finditer(&call_rx, &body_masked, 0, body_chars.len()) {
        let idx_name: String = group(&body_chars, &m, 1).iter().collect();
        let num_str: String = group(&body_chars, &m, 2).iter().collect();
        if indices.iter().any(|x| x == &idx_name) && parse_num(&num_str) == Some(stride) {
            edits.push((m[0].unwrap(), m[1].unwrap() - 1));
        }
    }
    if !edits.is_empty() {
        let mut next_chars = body_chars;
        for (s, e) in edits.into_iter().rev() {
            next_chars.splice(s..e, std::iter::empty());
        }
        body_text = next_chars.into_iter().collect();
        changed = true;
    }

    if !changed || body_text == body_orig {
        return None;
    }
    let mut next = source.to_vec();
    next.splice(body..fe, body_text.chars());
    Some(next)
}

/// Inline single-assignment staged stride-offset locals (`s32 off; ... off = idx * STRIDE;`)
/// so `find_accesses` and `find_elem_addrs` see `idx * STRIDE` directly.
fn inline_stride_offset_locals(source: &[char], name: &[char]) -> Option<Vec<char>> {
    let (fs, fe) = find(source, name)?;
    let masked = blank(source);
    let body = (fs..fe).find(|&k| masked[k] == '{')?;
    let body_orig: String = source[body..fe].iter().collect();
    let mut body_text = body_orig.clone();
    let mut changed = false;

    for _ in 0..3 {
        let mut did_inline = false;
        let current_lines: Vec<String> = body_text.lines().map(|l| l.to_string()).collect();
        let mut decl_vars: Vec<(usize, String)> = Vec::new();
        for (idx, line) in current_lines.iter().enumerate() {
            let t = line.trim();
            if let Some(semi) = t.strip_suffix(';') {
                let parts: Vec<&str> = semi.split_whitespace().collect();
                if parts.len() == 2
                    && matches!(parts[0], "s32" | "u32" | "int")
                    && parts[1].chars().all(is_ident_char)
                {
                    decl_vars.push((idx, parts[1].to_string()));
                }
            }
        }
        for (decl_idx, var) in decl_vars {
            if body_text.contains(&format!("&{var}")) {
                continue;
            }
            let mut assign_lines: Vec<(usize, String)> = Vec::new();
            let mut bad_write = false;
            for (i, line) in current_lines.iter().enumerate() {
                if i == decl_idx {
                    continue;
                }
                let t = line.trim();
                if let Some(rhs) = t
                    .strip_prefix(&format!("{var} = "))
                    .and_then(|r| r.strip_suffix(';'))
                {
                    assign_lines.push((i, rhs.trim().to_string()));
                } else if t.contains(&format!("{var}++"))
                    || t.contains(&format!("{var}--"))
                    || t.contains(&format!("{var} +="))
                    || t.contains(&format!("{var} -="))
                    || t.contains(&format!("{var}="))
                {
                    bad_write = true;
                    break;
                }
            }
            if bad_write || assign_lines.len() != 1 {
                continue;
            }
            let (assign_idx, rhs) = &assign_lines[0];
            // Match `<ident> * <stride>` where stride is a literal in 4..=0x1000.
            let Some(star) = rhs.find('*') else {
                continue;
            };
            let lhs_tok = rhs[..star].trim();
            let rhs_tok = rhs[star + 1..].trim();
            if lhs_tok.is_empty()
                || !lhs_tok.chars().all(is_ident_char)
                || lhs_tok == var
                || !parse_num(rhs_tok).is_some_and(|n| (4..=0x1000).contains(&n))
            {
                continue;
            }
            let mut rebuilt = Vec::with_capacity(current_lines.len());
            for (i, line) in current_lines.iter().enumerate() {
                if i == decl_idx || i == *assign_idx {
                    continue;
                }
                rebuilt.push(replace_ident_whole(line, &var, rhs));
            }
            body_text = rebuilt.join("\n");
            changed = true;
            did_inline = true;
            break;
        }
        if !did_inline {
            break;
        }
    }

    if !changed || body_text == body_orig {
        return None;
    }
    let mut next = source.to_vec();
    next.splice(body..fe, body_text.chars());
    Some(next)
}

fn apply_pool_retype(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<String>, i64)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let masked = blank(source);
    let Some(body) = (fs..fe).find(|&k| masked[k] == '{') else {
        return vec![];
    };
    let externs = find_externs(source, &masked, fs);
    if externs.is_empty() {
        return vec![];
    }
    let accesses = find_accesses(source, &masked, body, fe);
    if accesses.is_empty() {
        return vec![];
    }
    let elem_addrs = find_elem_addrs(source, &masked, body, fe, &accesses);
    let body_masked: String = masked[body..fe].iter().collect();

    let mut out: Vec<(Vec<char>, Vec<String>, i64)> = Vec::new();
    for ext in &externs {
        let list: Vec<&Access> = accesses.iter().filter(|a| a.sym == ext.sym).collect();
        if list.is_empty() {
            continue;
        }
        let addrs: Vec<&ElemAddr> = elem_addrs.iter().filter(|e| e.sym == ext.sym).collect();
        // Every mention of `ext.sym` in the function body must be one of our matched accesses
        // or bare element-address expressions.
        if count_ident_occurrences(&body_masked, &ext.sym) != list.len() + addrs.len() {
            continue;
        }
        let stride = list[0].stride;
        if !(4..=0x1000).contains(&stride)
            || !list.iter().all(|a| a.stride == stride)
            || !addrs.iter().all(|e| e.stride == stride)
        {
            continue;
        }
        // Collect unique (offset, ty) pairs and verify alignment / non-overlap / bounds.
        let mut members: Vec<(i64, String)> = Vec::new();
        let mut ok = true;
        for a in &list {
            if a.offset < 0 {
                ok = false;
                break;
            }
            match members.iter_mut().find(|(o, _)| *o == a.offset) {
                Some((_, t)) => match merge_field_type(t, &a.ty) {
                    Some(merged) => *t = merged,
                    None => ok = false,
                },
                None => members.push((a.offset, a.ty.clone())),
            }
        }
        if !ok || members.is_empty() {
            continue;
        }
        members.sort_by_key(|(o, _)| *o);
        let mut cursor = 0i64;
        let mut fields = String::new();
        for (at, ty) in &members {
            let Some(sz) = size_of(ty) else {
                ok = false;
                break;
            };
            if *at < cursor || *at % sz != 0 || *at + sz > stride {
                ok = false;
                break;
            }
            if *at > cursor {
                fields.push_str(&format!("    u8 pad{:X}[0x{:X}];\n", cursor, at - cursor));
            }
            fields.push_str(&format!("    {ty} f{at:X};\n"));
            cursor = at + sz;
        }
        if !ok {
            continue;
        }
        if cursor < stride {
            fields.push_str(&format!(
                "    u8 pad{:X}[0x{:X}];\n",
                cursor,
                stride - cursor
            ));
        }

        let rec = fresh_record_name(source);
        let mut next = source.to_vec();
        let mut edits: Vec<(usize, usize, String)> = list
            .iter()
            .map(|a| (a.start, a.end, format!("{}[{}].f{:X}", a.sym, a.index, a.offset)))
            .collect();
        for e in &addrs {
            let rep = if ext.is_ptr {
                format!("&{}[{}]", e.sym, e.index)
            } else {
                format!("(s32)&{}[{}]", e.sym, e.index)
            };
            edits.push((e.start, e.end, rep));
        }
        edits.push((
            ext.start,
            ext.end,
            format!(
                "typedef struct {{\n{fields}}} {rec};\nextern {rec} *{};",
                ext.sym
            ),
        ));
        edits.sort_by_key(|e| e.0);
        for (s, e, rep) in edits.into_iter().rev() {
            next.splice(s..e, rep.chars());
        }
        let mut indices: Vec<String> = Vec::new();
        for a in &list {
            if !indices.iter().any(|x| x == &a.index) {
                indices.push(a.index.clone());
            }
        }
        if !out.iter().any(|(t, _, _)| *t == next) {
            out.push((next, indices, stride));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut push_unique = |cand: Vec<char>| {
        if !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
    };
    for (cand, indices, stride) in apply_pool_retype(source, name) {
        push_unique(cand.clone());
        if let Some(cleaned) = strip_stray_stride_arg_and_pad(&cand, name, &indices, stride) {
            push_unique(cleaned);
        }
    }
    if let Some(inlined) = inline_stride_offset_locals(source, name) {
        for (cand, _, _) in apply_pool_retype(&inlined, name) {
            push_unique(cand);
        }
    }
    if let Some(stripped) = strip_param_copy_scaffold(source, name) {
        for (cand, _, _) in apply_pool_retype(&stripped, name) {
            push_unique(cand);
        }
        if let Some(inlined) = inline_stride_offset_locals(&stripped, name) {
            for (cand, _, _) in apply_pool_retype(&inlined, name) {
                push_unique(cand);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_pool_ptr_struct.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str, fn_name: &str) -> Vec<String> {
        variants(&cs(src), &cs(fn_name))
            .into_iter()
            .map(|(_, t)| t.iter().collect())
            .collect()
    }

    const BEST_SRC: &str = r#"s32 fault_assert(s32 *, s32 *, s32);
extern s32 gPool[];
extern u16 gCount;
extern char sMsg[];
extern char sFile[];

f32 get_val(u8 arg0)
{
    volatile s32 scratch;
  u8 var_a3;
  s32 temp_v1;

  temp_v1 = 0;
  do { var_a3 = arg0; } while (0);
  temp_v1 = var_a3;
  if (var_a3 >= gCount) {
    fault_assert(sMsg, sFile, 0x184);
  }
  if (temp_v1 >= gCount) {
    return 0.0f;
  }
  return *(f32 *)((u8 *)(gPool[0] + var_a3 * 0xB4) + 0x70);
}
"#;

    #[test]
    fn retypes_global_pool_and_strips_param_copy_scaffold() {
        let out = texts(BEST_SRC, "get_val");
        assert_eq!(out.len(), 2, "{out:?}");
        // First child: pure retype keeping existing locals.
        assert!(out[0].contains("typedef struct {"), "{}", out[0]);
        assert!(out[0].contains("    u8 pad0[0x70];\n    f32 f70;\n    u8 pad74[0x40];\n} PoolRecord;"), "{}", out[0]);
        assert!(out[0].contains("extern PoolRecord *gPool;"), "{}", out[0]);
        assert!(out[0].contains("return gPool[var_a3].f70;"), "{}", out[0]);
        // Second child: combined with scaffold strip + narrow param copy inlining.
        assert!(out[1].contains("extern PoolRecord *gPool;"), "{}", out[1]);
        assert!(out[1].contains("return gPool[arg0].f70;"), "{}", out[1]);
        assert!(!out[1].contains("scratch"), "{}", out[1]);
        assert!(!out[1].contains("var_a3"), "{}", out[1]);
        assert!(!out[1].contains("temp_v1"), "{}", out[1]);
    }

    #[test]
    fn skips_when_global_has_other_unmatched_uses_or_bad_offset() {
        let other_use = r#"extern s32 gPool[];
f32 f(u8 a)
{
  if (gPool[1] == 0) return 0.0f;
  return *(f32 *)((u8 *)(gPool[0] + a * 0xB4) + 0x70);
}
"#;
        assert!(texts(other_use, "f").is_empty());

        let oob = r#"extern s32 gPool[];
f32 f(u8 a)
{
  return *(f32 *)((u8 *)(gPool[0] + a * 0x40) + 0x70);
}
"#;
        assert!(texts(oob, "f").is_empty());
    }

    #[test]
    fn handles_parenthesized_stride_offset_and_stray_offset_call_arg() {
        let src = r#"s32 trace_log();
extern char sMsg[];
extern s32 gPool;
extern u16 gCount;

u8 alloc_slot(void) {
    u8 i;
    s32 pad;

    i = 0;
    do { if (gCount > 0) {
        do {
            if (*(u8 *)((u8 *)gPool + (i * 0xB4 + 0xAC)) == 0) {
                trace_log(sMsg, i, i * 0xB4);
                *(u8 *)((u8 *)gPool + i * 0xB4 + 0xAC) = 1;
                return i;
            }
            i++;
        } while ((s32)i < (s32)gCount);
    } } while (0);
    return 0xFF;
}
"#;
        let out = texts(src, "alloc_slot");
        assert_eq!(out.len(), 2, "{out:?}");
        // First child: pure struct pointer retype matching both parenthesized and flat forms.
        assert!(out[0].contains("extern PoolRecord *gPool;"), "{}", out[0]);
        assert!(out[0].contains("if (gPool[i].fAC == 0)"), "{}", out[0]);
        assert!(out[0].contains("gPool[i].fAC = 1;"), "{}", out[0]);
        // Second child: also drops unused `pad`, unwraps `do { if (...) } while (0);`, and drops stray `i * 0xB4`.
        assert!(out[1].contains("extern PoolRecord *gPool;"), "{}", out[1]);
        assert!(out[1].contains("trace_log(sMsg, i);"), "{}", out[1]);
        assert!(!out[1].contains("s32 pad;"), "{}", out[1]);
        assert!(!out[1].contains("while (0)"), "{}", out[1]);
    }

    #[test]
    fn handles_staged_stride_offset_elem_addr_and_mixed_byte_sign() {
        let src = r#"s32 reset_item(s32);
s32 stop_voice(u8);
s32 fault_assert(s32 *, s32 *, s32);
extern s32 gPool;
extern u16 gCount;
extern char sMsg[];
extern char sFile[];
void reset_slot(u8 arg0)
{
    u8 idx;
    s32 i;
    s32 off;
    idx = arg0;
    i = idx;
    if (idx >= gCount) {
        fault_assert((s32 *) sMsg, (s32 *) sFile, 0x115);
    }
    if (i < gCount) {
        off = idx * 180;
        if (*(s32 *) ((char *) gPool + off + 0xA0) != 0x11) {
            stop_voice(*(u8 *) ((char *) gPool + off + 0xAD));
            *(s32 *) ((char *) gPool + off + 0xA0) = 0;
            *(s8 *) ((char *) gPool + off + 0xAD) = 0x11;
            *(s8 *) ((char *) gPool + off + 0xB0) = 0;
        }
        reset_item(gPool + off);
    }
}
"#;
        let out = texts(src, "reset_slot");
        assert_eq!(out.len(), 2, "{out:?}");
        // First child: inlines `off = idx * 180`, keeps `idx`/`i`, retypes `gPool`, merges u8/s8 at 0xAD to u8, rewrites `gPool + off` to `(s32)&gPool[idx]`.
        assert!(out[0].contains("extern PoolRecord *gPool;"), "{}", out[0]);
        assert!(out[0].contains("    u8 fAD;\n"), "{}", out[0]);
        assert!(out[0].contains("gPool[idx].fA0 != 0x11"), "{}", out[0]);
        assert!(out[0].contains("reset_item((s32)&gPool[idx]);"), "{}", out[0]);
        assert!(!out[0].contains("off"), "{}", out[0]);
        // Second child: also strips `idx`/`i` param-copy locals and indexes directly by `arg0`.
        assert!(out[1].contains("extern PoolRecord *gPool;"), "{}", out[1]);
        assert!(out[1].contains("gPool[arg0].fA0 != 0x11"), "{}", out[1]);
        assert!(out[1].contains("stop_voice(gPool[arg0].fAD);"), "{}", out[1]);
        assert!(out[1].contains("reset_item((s32)&gPool[arg0]);"), "{}", out[1]);
        assert!(!out[1].contains("idx"), "{}", out[1]);
        assert!(!out[1].contains("s32 i;"), "{}", out[1]);
        assert!(!out[1].contains("off"), "{}", out[1]);
    }
}
