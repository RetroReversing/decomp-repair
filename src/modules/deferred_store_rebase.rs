//! Fold a deferred store of a single-use temporary back to its load site,
//! rebasing the store's byte offset across any intervening pointer step.
//!
//! Matched on `func_8031C324` in Aero Fighters Assault (`ido-7.1 -O2 -mips2`),
//! 17 instructions, 25 -> 0 with this single edit. IDO's scheduler can hoist a
//! float load (`lwc1 $f4, %lo(D_...)`) above intervening stores while sinking
//! its matching store (`swc1 $f4, 0xC4($a0)`) into a `jal` delay slot after
//! `addiu $a0, $a0, 4`. When C splits this into `temp = D_...; ...; arg0 = (u8 *)arg0 + 4; *(f32 *)((char *)arg0 + 0xC4) = temp;`,
//! `temp` becomes a live-across-statements variable that IDO's `uopt` allocates
//! to `$f0` (pushing `0.0f` to `$f2`). Folding the store back to the load site
//! with the rebased offset `0xC4 + 4 = 0xC8` eliminates `temp`, letting `uopt`
//! keep `0.0f` in `$f0` and `ugen` allocate the load to `$f4` while IDO still
//! schedules the `swc1` into the `jal` delay slot.
//!
//! `deferred_store_rebase`:
//! Within the target function body, for each single-use local `T` assigned
//! `T = <rhs>;` at line `i` and stored once at line `j > i` via a raw byte-offset
//! dereference (`*((Type *)(((BytePtr *)base) + off)) = T;` or
//! `M2C_FIELD(base, Type *, off) = T;`) with no control flow or calls between
//! `i` and `j`, accumulate any constant byte-pointer steps on `base` between
//! `i` and `j` (`delta`), check that the target offset is not referenced in
//! between, replace line `i` with the rebased direct store (`off + delta`),
//! remove line `j`, and drop `T`'s unused declaration.

use super::csource::{blank, find};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "deferred_store_rebase",
    families: &["deferred_store_rebase"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "deferred_store_rebase";
const LIMIT: usize = 8;

fn is_ident(s: &str) -> bool {
    let mut c = s.chars();
    matches!(c.next(), Some(ch) if ch.is_ascii_alphabetic() || ch == '_')
        && c.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn count_ident(haystack: &str, name: &str) -> usize {
    let mut count = 0;
    let bytes = haystack.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            if &haystack[start..i] == name {
                // Skip field names after `.` or `->`
                let prev = haystack[..start].trim_end();
                if !prev.ends_with('.') && !prev.ends_with("->") {
                    count += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    count
}

fn parse_int(s: &str) -> Option<(i64, bool)> {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("-0x").or_else(|| t.strip_prefix("-0X")) {
        i64::from_str_radix(rest, 16).ok().map(|v| (-v, true))
    } else if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(rest, 16).ok().map(|v| (v, true))
    } else {
        t.parse::<i64>().ok().map(|v| (v, false))
    }
}

fn format_offset(val: i64, is_hex: bool) -> String {
    if is_hex {
        if val < 0 {
            format!("-0x{:X}", -val)
        } else {
            format!("0x{:X}", val)
        }
    } else {
        val.to_string()
    }
}

fn is_byte_ptr_cast(cast: &str) -> bool {
    let norm: String = cast.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        norm.as_str(),
        "char *"
            | "char*"
            | "unsigned char *"
            | "unsigned char*"
            | "signed char *"
            | "signed char*"
            | "u8 *"
            | "u8*"
            | "s8 *"
            | "s8*"
    )
}

fn strip_outer_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        if !(t.starts_with('(') && t.ends_with(')')) {
            return t;
        }
        let mut depth = 0i32;
        let mut wraps_all = true;
        for (idx, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && idx + 1 < t.len() {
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

/// Match `((byte_ptr *) base)` or `(byte_ptr *) base` and return `base`.
fn parse_byte_cast_base(expr: &str) -> Option<&str> {
    let t = strip_outer_parens(expr);
    if !t.starts_with('(') {
        return None;
    }
    let close = t.find(')')?;
    let cast = &t[1..close];
    if !is_byte_ptr_cast(cast) {
        return None;
    }
    let rest = strip_outer_parens(&t[close + 1..]);
    if is_ident(rest) {
        Some(rest)
    } else {
        None
    }
}

/// Match `base = ((byte_ptr *) base) + K;` or `base += K;` or `base = base + K;`.
fn parse_ptr_step(line: &str, base: &str) -> Option<i64> {
    let body = line.trim().strip_suffix(';')?;
    if let Some((lhs, rhs)) = body.split_once("+=") {
        if lhs.trim() == base {
            return parse_int(rhs).map(|(v, _)| v);
        }
    }
    if let Some((lhs, rhs)) = body.split_once("-=") {
        if lhs.trim() == base {
            return parse_int(rhs).map(|(v, _)| -v);
        }
    }
    let (lhs, rhs) = body.split_once('=')?;
    if lhs.trim() != base {
        return None;
    }
    let rhs = strip_outer_parens(rhs);
    // Split on last top-level '+' or '-'
    let mut depth = 0i32;
    let mut split_pos = None;
    let mut sign = 1i64;
    for (idx, ch) in rhs.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            '+' if depth == 0 && idx > 0 => {
                split_pos = Some(idx);
                sign = 1;
            }
            '-' if depth == 0 && idx > 0 => {
                split_pos = Some(idx);
                sign = -1;
            }
            _ => {}
        }
    }
    let pos = split_pos?;
    let left = rhs[..pos].trim();
    let right = rhs[pos + 1..].trim();
    let (k, _) = parse_int(right)?;
    if parse_byte_cast_base(left) == Some(base) {
        return Some(sign * k);
    }
    None
}

/// A parsed raw-offset store LHS: prefix + offset + suffix, plus base and parsed offset.
struct OffsetStore {
    base: String,
    offset: i64,
    is_hex: bool,
    prefix: String,
    suffix: String,
}

/// Match `* ( (T *) ( ( (byte_ptr *) base ) + off ) ) = rhs;` or `M2C_FIELD(base, T *, off) = rhs;`.
fn parse_offset_store(line: &str, expected_rhs: &str) -> Option<OffsetStore> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let lhs = lhs.trim();
    if rhs.trim() != expected_rhs {
        return None;
    }
    if lhs.ends_with(['!', '<', '>', '=', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }

    // Form 1: M2C_FIELD(base, T *, off)
    if let Some(inner) = lhs.strip_prefix("M2C_FIELD(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').collect();
        if parts.len() == 3 {
            let base = parts[0].trim();
            let ty = parts[1].trim();
            let off_str = parts[2].trim();
            if is_ident(base) {
                if let Some((offset, is_hex)) = parse_int(off_str) {
                    return Some(OffsetStore {
                        base: base.to_string(),
                        offset,
                        is_hex,
                        prefix: format!("M2C_FIELD({base}, {ty}, "),
                        suffix: ")".to_string(),
                    });
                }
            }
        }
        return None;
    }

    // Form 2: *((T *) (((byte_ptr *) base) + off)) or *(T *)((byte_ptr *)base + off)
    if !lhs.starts_with('*') {
        return None;
    }
    // Find the last top-level '+' or '-' inside the innermost base+off expression.
    // Walk from the end looking for `<op> <int>` before closing parens.
    let mut end = lhs.len();
    while end > 0 && lhs.as_bytes()[end - 1] == b')' {
        end -= 1;
    }
    let before_close = lhs[..end].trim_end();
    // Find the `+` or `-` preceding the offset token.
    let mut op_idx = None;
    for (idx, ch) in before_close.char_indices().rev() {
        if ch == '+' || ch == '-' {
            let after = before_close[idx + 1..].trim();
            if !after.is_empty() && parse_int(after).is_some() {
                op_idx = Some(idx);
                break;
            }
        }
    }
    let op_pos = op_idx?;
    let op_char = before_close.as_bytes()[op_pos] as char;
    let off_str = before_close[op_pos + 1..].trim();
    let (raw_off, is_hex) = parse_int(off_str)?;
    let offset = if op_char == '-' { -raw_off } else { raw_off };

    // Extract the byte-cast base immediately before `op_pos`.
    // Find matching '(' enclosing the `((byte_ptr *) base) + off` sum.
    let before_op = before_close[..op_pos].trim_end();
    // Find the opening '(' for this sum expression by walking backwards with paren depth.
    let mut depth = 0i32;
    let mut sum_start = None;
    for (idx, ch) in before_op.char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    sum_start = Some(idx + 1);
                    break;
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    let base_expr = &before_op[sum_start?..];
    let base = parse_byte_cast_base(base_expr)?;

    // Build prefix up to the `+ ` (or replace `- ` with `+ ` / signed offset).
    let off_start = op_pos + 1
        + before_close[op_pos + 1..]
            .find(|c: char| !c.is_whitespace())
            .unwrap_or(0);
    let prefix = if op_char == '-' {
        // Normalize ` - <off>` to ` + <rebased>` if rebased >= 0, handled at format time:
        // keep everything up to op_pos, then `+ `
        format!("{}+ ", &lhs[..op_pos])
    } else {
        lhs[..off_start].to_string()
    };
    let suffix = lhs[end..].to_string();

    Some(OffsetStore {
        base: base.to_string(),
        offset,
        is_hex,
        prefix,
        suffix,
    })
}

/// Parse `T = <rhs>;` where `T` is a plain identifier.
fn parse_temp_assign(line: &str) -> Option<(String, String, String)> {
    let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    let lhs = lhs.trim();
    let rhs = rhs.trim();
    if !is_ident(lhs) || rhs.is_empty() || rhs.starts_with('=') {
        return None;
    }
    // Avoid matching declarations like `f32 temp = x;` (lhs would contain a space, already rejected by is_ident).
    Some((indent, lhs.to_string(), rhs.to_string()))
}

fn has_control_flow_or_call(line: &str) -> bool {
    let t = line.trim();
    if t.is_empty() {
        return false;
    }
    if t.contains('{') || t.contains('}') || t.ends_with(':') {
        return true;
    }
    for kw in ["if", "else", "for", "while", "do", "switch", "case", "goto", "return", "break", "continue"] {
        if t.starts_with(kw)
            && t.as_bytes()
                .get(kw.len())
                .map_or(true, |b| !(b.is_ascii_alphanumeric() || *b == b'_'))
        {
            return true;
        }
    }
    // Check for function calls: `ident(` where ident is not `M2C_FIELD` or `sizeof`.
    let bytes = t.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        if bytes[i].is_ascii_alphabetic() || bytes[i] == b'_' {
            let start = i;
            i += 1;
            while i < n && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let name = &t[start..i];
            let rest = t[i..].trim_start();
            if rest.starts_with('(') && name != "M2C_FIELD" && name != "sizeof" {
                return true;
            }
        } else {
            i += 1;
        }
    }
    false
}

fn is_standalone_decl(line: &str, name: &str) -> bool {
    let Some(body) = line.trim().strip_suffix(';') else {
        return false;
    };
    if body.contains('=') || body.contains(',') || body.contains('(') || body.contains('[') {
        return false;
    }
    let trimmed = body.trim_end();
    let Some(before) = trimmed.strip_suffix(name) else {
        return false;
    };
    if before.is_empty() {
        return false;
    }
    let last = before.chars().last().unwrap();
    last.is_whitespace() || last == '*'
}

fn line_mentions_offset(line: &str, base: &str, off: i64) -> bool {
    if count_ident(line, base) == 0 {
        return false;
    }
    let hex_up = format!("0x{:X}", off);
    let hex_lo = format!("0x{:x}", off);
    let dec = off.to_string();
    line.contains(&hex_up) || line.contains(&hex_lo) || line.contains(&format!("+ {dec}"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening = match (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') {
        Some(o) => o,
        None => return vec![],
    };
    let func_end = span.1.min(source.len());
    let prefix_src: String = source[..opening].iter().collect();
    let body_src: String = source[opening..func_end].iter().collect();
    let suffix_src: String = source[func_end..].iter().collect();
    let clean_body: String = clean[opening..func_end].iter().collect();

    let lines: Vec<&str> = body_src.split_inclusive('\n').collect();
    let clean_lines: Vec<&str> = clean_body.split_inclusive('\n').collect();
    if lines.len() != clean_lines.len() {
        return vec![];
    }

    let mut out = Vec::new();
    for i in 0..lines.len() {
        let Some((indent, temp, rhs)) = parse_temp_assign(clean_lines[i]) else {
            continue;
        };
        if has_control_flow_or_call(clean_lines[i]) {
            continue;
        }
        // Single-use local: decl + assign + store = 3 occurrences in body.
        if count_ident(&clean_body, &temp) != 3 {
            continue;
        }
        let decl_idx = (0..i).find(|&k| is_standalone_decl(clean_lines[k], &temp));
        let Some(decl_idx) = decl_idx else {
            continue;
        };

        // Scan forward for the single store of `temp`.
        for j in (i + 1)..lines.len() {
            if has_control_flow_or_call(clean_lines[j]) {
                break;
            }
            let Some(store) = parse_offset_store(clean_lines[j], &temp) else {
                if count_ident(clean_lines[j], &temp) > 0 {
                    break;
                }
                continue;
            };

            // Accumulate byte-pointer steps on `store.base` across (i+1)..j.
            let mut delta = 0i64;
            let mut safe = true;
            let mut cur_delta = 0i64;
            // First compute total delta
            for k in (i + 1)..j {
                if let Some(step) = parse_ptr_step(clean_lines[k], &store.base) {
                    delta += step;
                } else if let Some((lhs, _)) = clean_lines[k].trim().split_once('=') {
                    if lhs.trim() == store.base {
                        safe = false;
                        break;
                    }
                }
            }
            if !safe {
                break;
            }
            let new_off = store.offset + delta;
            if new_off < 0 && store.offset >= 0 {
                break;
            }
            // Verify no intervening line accesses the target offset relative to `store.base` at that point.
            for k in (i + 1)..j {
                if let Some(step) = parse_ptr_step(clean_lines[k], &store.base) {
                    cur_delta += step;
                    continue;
                }
                let off_at_k = new_off - cur_delta;
                if line_mentions_offset(clean_lines[k], &store.base, off_at_k) {
                    safe = false;
                    break;
                }
            }
            if !safe {
                break;
            }

            let nl = if lines[i].ends_with('\n') { "\n" } else { "" };
            let off_fmt = format_offset(new_off, store.is_hex);
            let new_store = format!("{}{}{}{} = {};{}", indent, store.prefix, off_fmt, store.suffix, rhs, nl);

            let mut next_body = String::with_capacity(body_src.len());
            for (idx, l) in lines.iter().enumerate() {
                if idx == decl_idx || idx == j {
                    continue;
                } else if idx == i {
                    next_body.push_str(&new_store);
                } else {
                    next_body.push_str(l);
                }
            }
            let mut full = String::with_capacity(source.len());
            full.push_str(&prefix_src);
            full.push_str(&next_body);
            full.push_str(&suffix_src);
            out.push((cs(FAMILY), cs(&full)));
            break;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deferred_store_rebase.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const AERO_SRC: &str = r#"s32 math_mtx4Identity(void);
extern f32 D_8034779C;
void func_8031C324(void *arg0)
{
  f32 temp_f4;
  *((f32 *) (((char *) arg0) + 0xC0)) = 0.0f;
  temp_f4 = D_8034779C;
  *((s16 *) (((char *) arg0) + 0xE8)) = 0;
  *((s8 *) (((char *) arg0) + 0xEA)) = 1;
  arg0 = ((unsigned char *) arg0) + 4;
  *((f32 *) (((char *) arg0) + 0xCC)) = 0.0f;
  *((f32 *) (((char *) arg0) + 0xC4)) = temp_f4;
  math_mtx4Identity();
}
"#;

    #[test]
    fn folds_and_rebases_across_pointer_step() {
        let res = variants(&cs(AERO_SRC), &cs("func_8031C324"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert!(!out.contains("temp_f4"), "{out}");
        assert!(
            out.contains("*((f32 *) (((char *) arg0) + 0xC8)) = D_8034779C;"),
            "{out}"
        );
        assert!(out.contains("*((f32 *) (((char *) arg0) + 0xCC)) = 0.0f;"), "{out}");
    }

    #[test]
    fn skips_when_intervening_call_or_aliasing_offset() {
        let with_call = AERO_SRC.replace(
            "*((s8 *) (((char *) arg0) + 0xEA)) = 1;",
            "helper(arg0);",
        );
        assert!(variants(&cs(&with_call), &cs("func_8031C324")).is_empty());

        let with_alias = AERO_SRC.replace(
            "*((s8 *) (((char *) arg0) + 0xEA)) = 1;",
            "*((f32 *) (((char *) arg0) + 0xC8)) = 1.0f;",
        );
        assert!(variants(&cs(&with_alias), &cs("func_8031C324")).is_empty());
    }

    #[test]
    fn supports_m2c_field_and_zero_delta() {
        let src = r#"void f(u8 *arg0) {
    f32 t;
    M2C_FIELD(arg0, f32 *, 0x10) = 0.0f;
    t = gVal;
    M2C_FIELD(arg0, s16 *, 0x20) = 1;
    M2C_FIELD(arg0, f32 *, 0x14) = t;
}
"#;
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let out: String = res[0].1.iter().collect();
        assert!(!out.contains("f32 t;"), "{out}");
        assert!(out.contains("M2C_FIELD(arg0, f32 *, 0x14) = gVal;"), "{out}");
    }
}
