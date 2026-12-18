//! Rust-only repair: when a function's first pointer parameter (`arg0`, arriving in `$a0`) is
//! saved into a callee-saved register (`$s1`) while a loop-reloaded pointer local (`var_a0` /
//! `list`) is allocated to `$v1` or `$a2` instead of `$a0`, save `arg0` into a local carrier
//! (`__repair_self = arg0;`) and reuse `arg0` for the reloaded pointer local so IDO gives it
//! the `$a0` register preference (and base-first `addu` operand order).
//!
//! When m2c also emitted the reloaded local as a phantom trailing call argument (e.g.
//! `func_8022ADA8(dx, dy, var_a0)` because `$a0` still held a value at the call site), neither
//! dropping the phantom argument alone (30 -> 30, moving `$a2` to `$v1`) nor reusing `arg0` alone
//! (30 -> 130) improves the score; emit the combined child that drops the trailing argument and
//! its prototype parameter together with the `arg0` carrier reuse.
//!
//! Case: `func_802DA46C` (70 insns, Aero Fighters Assault, `ido-5.3 -O2 -mips2 -G 0 -non_shared
//! -Xcpluscomm -Wab,-r4300_mul`): combined edit moves saved best from 30 -> 0 (byte-identical).
use super::c_scan::{close, enclosing_block, header_before};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::wave3_m_util::{grp, rstrip};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "param_a0_carrier_reuse",
    families: &["param_a0_carrier_reuse"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "param_a0_carrier_reuse";
const MAX_VARIANTS: usize = 4;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn to_string(chars: &[char]) -> String {
    chars.iter().collect()
}

fn normalize_type(raw: &str) -> String {
    let mut out = String::new();
    let mut prev_alnum = false;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_whitespace() {
            pending_space = true;
            continue;
        }
        let is_alnum = ch.is_ascii_alphanumeric() || ch == '_';
        if pending_space && prev_alnum && is_alnum {
            out.push(' ');
        }
        out.push(ch);
        prev_alnum = is_alnum;
        pending_space = false;
    }
    out
}

/// Extract `(param_name, raw_type, normalized_type)` for the first parameter of the function.
fn parse_first_param(clean: &[char], fn_start: usize, opening: usize) -> Option<(String, String, String)> {
    let header = to_string(&clean[fn_start..opening]);
    let close_p = header.rfind(')')?;
    let mut depth = 0usize;
    let mut open_p = None;
    for (idx, ch) in header[..=close_p].char_indices().rev() {
        match ch {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open_p = Some(idx);
                    break;
                }
            }
            _ => {}
        }
    }
    let open_p = open_p?;
    let inner = header[open_p + 1..close_p].trim();
    if inner.is_empty() || inner == "void" {
        return None;
    }
    let first = inner.split(',').next()?.trim();
    if first.is_empty() || first == "..." || first.contains('[') || first.contains('(') {
        return None;
    }
    let name_start = first
        .char_indices()
        .rev()
        .take_while(|&(_, c)| c.is_ascii_alphanumeric() || c == '_')
        .last()
        .map(|(i, _)| i)?;
    let name = &first[name_start..];
    let raw_ty = first[..name_start].trim();
    let norm_ty = normalize_type(raw_ty);
    if !name.is_empty()
        && norm_ty.ends_with('*')
        && name.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
    {
        Some((name.to_string(), raw_ty.to_string(), norm_ty))
    } else {
        None
    }
}

struct LocalDecl {
    name: String,
    raw_ty: String,
    norm_ty: String,
    line_start: usize,
    line_end: usize,
    indent: String,
}

/// Find leading single-variable local declarations `TYPE name;` in the function body.
fn parse_leading_decls(clean: &[char], source: &[char], body_start: usize, body_end: usize) -> (Vec<LocalDecl>, usize) {
    let decl_rx = re(&format!(
        r"(?m)^([ \t]*)((?:(?:unsigned|signed|const|register|static)\s+)*[A-Za-z_]\w*(?:\s*\*+)?)(?:\s+|(?<=\*))\s*({IDENT})\s*(?:\[[^\]]*\])?\s*;[ \t]*\r?\n?"
    ));
    let mut decls = Vec::new();
    let mut stmt_start = body_start;
    let mut pos = body_start;
    // Advance past the rest of the opening `{` line so `pos` starts at column 0 of the first body line.
    while pos < body_end && clean[pos] != '\n' && clean[pos].is_whitespace() {
        pos += 1;
    }
    if pos < body_end && clean[pos] == '\n' {
        pos += 1;
    }
    stmt_start = pos;
    // Walk contiguous declaration lines at the top of the function body.
    while pos < body_end {
        // Skip blank lines / comment-only lines.
        let line_start = pos;
        let mut line_end = pos;
        while line_end < body_end && clean[line_end] != '\n' {
            line_end += 1;
        }
        if line_end < body_end && clean[line_end] == '\n' {
            line_end += 1;
        }
        let line_str = to_string(&clean[line_start..line_end]);
        if line_str.trim().is_empty() {
            pos = line_end;
            stmt_start = pos;
            continue;
        }
        let Some(m) = decl_rx.match_at(clean, line_start) else {
            break;
        };
        if m[0] != Some(line_start) || m[1].unwrap_or(0) > line_end {
            break;
        }
        let indent = to_string(grp(clean, &m, 1).unwrap());
        let raw_ty = to_string(grp(clean, &m, 2).unwrap()).trim().to_string();
        if matches!(
            raw_ty.as_str(),
            "return" | "goto" | "else" | "case" | "typedef" | "extern" | "struct" | "union" | "enum" | "do" | "if" | "for" | "while" | "switch"
        ) {
            break;
        }
        let name = to_string(grp(clean, &m, 3).unwrap());
        let is_array = line_str.contains('[');
        if !is_array && line_end <= source.len() {
            let norm_ty = normalize_type(&raw_ty);
            decls.push(LocalDecl {
                name,
                raw_ty,
                norm_ty,
                line_start,
                line_end,
                indent,
            });
        }
        pos = line_end;
        stmt_start = pos;
    }
    (decls, stmt_start)
}

fn ident_uses(clean: &[char], name: &str, low: usize, high: usize) -> Vec<(usize, usize)> {
    let high = high.min(clean.len());
    let low = low.min(high);
    if low >= high {
        return vec![];
    }
    let pat = re(&format!(r"(?<![\w.]){}\b", esc(&cs(name))));
    pat.find_all(&clean[low..high])
        .into_iter()
        .filter(|m| {
            let abs = low + m[0].unwrap();
            !rstrip(&clean[..abs]).ends_with(&['-', '>'])
        })
        .map(|m| (low + m[0].unwrap(), low + m[1].unwrap()))
        .collect()
}

fn is_address_taken(clean: &[char], name: &str, low: usize, high: usize) -> bool {
    let pat = re(&format!(r"(?<!&)&\s*\(*\s*{}\b", esc(&cs(name))));
    pat.search(slice(clean, low, high), 0).is_some()
}

fn is_assigned(clean: &[char], name: &str, low: usize, high: usize) -> bool {
    let pat = re(&format!(
        r"(?<![\w.]){}\s*(?:[+\-*/%&|^]|<<|>>)?=(?!=)",
        esc(&cs(name))
    ));
    for m in finditer(&pat, clean, low, high) {
        let abs = m[0].unwrap();
        if !rstrip(&clean[..abs]).ends_with(&['-', '>']) {
            return true;
        }
    }
    false
}

fn inside_real_loop(clean: &[char], pos: usize, body_start: usize) -> bool {
    let loop_for_while = re(r"^(?:for|while)\b");
    let loop_do = re(r"^do\b");
    let mut cur = match enclosing_block(clean, pos as isize, body_start as isize) {
        Some(b) => b,
        None => return false,
    };
    while cur >= body_start as isize {
        let Some(hdr) = header_before(clean, cur) else {
            return false;
        };
        if loop_for_while.match_at(&hdr, 0).is_some() {
            return true;
        }
        if loop_do.match_at(&hdr, 0).is_some() {
            if let Some(closing) = close(clean, cur, &['{'], &['}']) {
                if closing >= 0 {
                    let after = slice(clean, closing as usize + 1, clean.len());
                    let while_zero = re(r"^\s*while\s*\(\s*0\s*\)\s*;");
                    if while_zero.match_at(after, 0).is_none() {
                        return true;
                    }
                }
            }
        }
        cur = match enclosing_block(clean, cur, body_start as isize) {
            Some(parent) if parent < cur => parent,
            _ => break,
        };
    }
    false
}

/// Find simple assignments `local = RHS;` in `clean[low..high]`. Returns `(lhs_start, lhs_end, rhs_start, rhs_end)`.
fn find_assignments(clean: &[char], name: &str, low: usize, high: usize) -> Vec<(usize, usize, usize, usize)> {
    let pat = re(&format!(
        r"(?<![\w.])({})\s*=(?!=)([^;]+);",
        esc(&cs(name))
    ));
    let mut out = Vec::new();
    for m in finditer(&pat, clean, low, high) {
        let lhs_s = m[2].unwrap();
        let lhs_e = m[3].unwrap();
        let rhs_s = m[4].unwrap();
        let rhs_e = m[5].unwrap();
        if !rstrip(&clean[..lhs_s]).ends_with(&['-', '>']) {
            out.push((lhs_s, lhs_e, rhs_s, rhs_e));
        }
    }
    out
}

/// Split top-level comma-separated spans inside `chars[start..end]`.
fn split_top_level_args(chars: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut cur = start;
    for i in start..end {
        match chars[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                parts.push((cur, i));
                cur = i + 1;
            }
            _ => {}
        }
    }
    if cur <= end && !to_string(&chars[cur..end]).trim().is_empty() {
        parts.push((cur, end));
    }
    parts
}

/// Find calls `callee(..., local)` where `local` is the final argument (with >= 2 args).
/// Returns `(callee_name, comma_pos, arg_end, total_args)`.
fn find_trailing_arg_calls(
    clean: &[char],
    local: &str,
    low: usize,
    high: usize,
) -> Vec<(String, usize, usize, usize)> {
    let call_rx = re(&format!(r"\b({IDENT})\s*\("));
    let mut out = Vec::new();
    for m in finditer(&call_rx, clean, low, high) {
        let callee = to_string(grp(clean, &m, 1).unwrap());
        if matches!(
            callee.as_str(),
            "if" | "while" | "for" | "switch" | "return" | "sizeof"
        ) {
            continue;
        }
        let open_paren = m[1].unwrap() - 1;
        let Some(close_paren) = close(clean, open_paren as isize, &['('], &[')']) else {
            continue;
        };
        if close_paren < 0 || close_paren as usize >= high {
            continue;
        }
        let cp = close_paren as usize;
        let args = split_top_level_args(clean, open_paren + 1, cp);
        if args.len() < 2 {
            continue;
        }
        let (last_s, last_e) = *args.last().unwrap();
        let last_trimmed = to_string(&clean[last_s..last_e]).trim().to_string();
        if last_trimmed == local {
            // comma is immediately before last_s (at args[len-2].1)
            let comma_pos = args[args.len() - 2].1;
            out.push((callee, comma_pos, cp, args.len()));
        }
    }
    out
}

/// Find a prototype `RET callee(p1, ..., pn);` before `fn_start` matching `arity` parameters,
/// and return the span `(comma_pos, close_paren)` to drop the final parameter.
fn find_prototype_last_param(
    clean: &[char],
    callee: &str,
    arity: usize,
    fn_start: usize,
) -> Option<(usize, usize)> {
    let proto_rx = re(&format!(r"\b{}\s*\(", esc(&cs(callee))));
    for m in finditer(&proto_rx, clean, 0, fn_start) {
        let open_paren = m[1].unwrap() - 1;
        let Some(close_paren) = close(clean, open_paren as isize, &['('], &[')']) else {
            continue;
        };
        if close_paren < 0 || close_paren as usize >= fn_start {
            continue;
        }
        let cp = close_paren as usize;
        // Must be followed by `;` (a prototype, not a definition).
        let after = to_string(slice(clean, cp + 1, (cp + 16).min(fn_start)));
        if !after.trim_start().starts_with(';') {
            continue;
        }
        let params = split_top_level_args(clean, open_paren + 1, cp);
        if params.len() == arity {
            let last_param = to_string(&clean[params[arity - 1].0..params[arity - 1].1]);
            if last_param.contains('*') {
                return Some((params[arity - 2].1, cp));
            }
        }
    }
    None
}

fn format_decl(indent: &str, raw_ty: &str, name: &str) -> String {
    if raw_ty.ends_with('*') {
        format!("{indent}{raw_ty}{name};\n")
    } else {
        format!("{indent}{raw_ty} {name};\n")
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(v) = view(source, name) else {
        return vec![];
    };
    let clean = &v.clean;
    let body_start = v.opening + 1;
    let body_end = v.end;

    let Some((p0_name, p0_raw_ty, p0_norm_ty)) = parse_first_param(clean, 0, v.opening) else {
        return vec![];
    };
    if is_address_taken(clean, &p0_name, body_start, body_end)
        || is_assigned(clean, &p0_name, body_start, body_end)
    {
        return vec![];
    }

    let (decls, stmt_start) = parse_leading_decls(clean, source, body_start, body_end);
    if stmt_start >= body_end {
        return vec![];
    }
    let p0_uses = ident_uses(clean, &p0_name, stmt_start, body_end);
    if p0_uses.is_empty() {
        return vec![];
    }

    // Pick a fresh local carrier name for saving `p0`.
    let self_name = if ident_uses(clean, "__repair_self", 0, clean.len()).is_empty() {
        "__repair_self"
    } else {
        "__repair_self_a0"
    };

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: Vec<Vec<char>> = Vec::new();

    for d in &decls {
        if out.len() >= MAX_VARIANTS {
            break;
        }
        if !d.norm_ty.ends_with('*') || d.name == p0_name {
            continue;
        }
        if is_address_taken(clean, &d.name, stmt_start, body_end) {
            continue;
        }
        let assigns = find_assignments(clean, &d.name, stmt_start, body_end);
        if assigns.len() < 2 {
            continue;
        }
        // Require at least one assignment inside a loop that reloads from `p0`.
        let has_loop_reload_from_p0 = assigns.iter().any(|&(lhs_s, _, rhs_s, rhs_e)| {
            inside_real_loop(clean, lhs_s, body_start)
                && !ident_uses(clean, &p0_name, rhs_s, rhs_e).is_empty()
        });
        if !has_loop_reload_from_p0 {
            continue;
        }

        let local_uses = ident_uses(clean, &d.name, stmt_start, body_end);
        if local_uses.is_empty() {
            continue;
        }

        let needs_cast = p0_norm_ty == "void*" && d.norm_ty != "void*";
        let lhs_set: Vec<(usize, usize)> = assigns.iter().map(|&(s, e, _, _)| (s, e)).collect();

        // Check if `d.name` is passed as a trailing argument to a call (m2c phantom arg).
        let trailing_calls = find_trailing_arg_calls(clean, &d.name, stmt_start, body_end);

        // Helper to build a candidate, optionally dropping trailing arg calls + prototypes.
        let mut emit_candidate = |drop_trailing: bool| {
            if out.len() >= MAX_VARIANTS {
                return;
            }
            let mut edits: Vec<Edit> = Vec::new();
            // 1. Replace local's declaration with carrier declaration.
            let decl_repl = format_decl(&d.indent, &p0_raw_ty, self_name);
            edits.push((d.line_start, d.line_end, cs(&decl_repl)));

            // 2. Insert `self_name = p0_name;` at the start of statements.
            let init_stmt = format!("{}{self_name} = {p0_name};\n", d.indent);
            edits.push((stmt_start, stmt_start, cs(&init_stmt)));

            // 3. Rewrite all uses of `p0_name` in statements to `self_name`.
            for &(s, e) in &p0_uses {
                edits.push((s, e, cs(self_name)));
            }

            // 4. Collect spans removed by dropping trailing args (so we don't overlap edits).
            let mut dropped_spans: Vec<(usize, usize)> = Vec::new();
            if drop_trailing {
                let mut protos_done: Vec<(usize, usize)> = Vec::new();
                for (callee, comma_pos, cp, arity) in &trailing_calls {
                    edits.push((*comma_pos, *cp, vec![]));
                    dropped_spans.push((*comma_pos, *cp));
                    if let Some((p_comma, p_cp)) =
                        find_prototype_last_param(clean, callee, *arity, v.opening)
                    {
                        if !protos_done.contains(&(p_comma, p_cp)) {
                            protos_done.push((p_comma, p_cp));
                            edits.push((p_comma, p_cp, vec![]));
                        }
                    }
                }
            }

            // 5. Rewrite all remaining uses of `d.name` in statements to `p0_name` (or cast).
            for &(s, e) in &local_uses {
                if dropped_spans.iter().any(|&(ds, de)| s >= ds && e <= de) {
                    continue;
                }
                let is_lhs = lhs_set.contains(&(s, e));
                let repl = if needs_cast && !is_lhs {
                    format!("(({}) {})", d.raw_ty, p0_name)
                } else {
                    p0_name.clone()
                };
                edits.push((s, e, cs(&repl)));
            }

            let cand = edit(source, &edits);
            if cand != source && !seen.contains(&cand) {
                seen.push(cand.clone());
                out.push((cs(FAMILY), cand));
            }
        };

        if !trailing_calls.is_empty() {
            emit_candidate(true);
        }
        emit_candidate(false);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "param_a0_carrier_reuse.variants" => {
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
    fn reuses_arg0_for_reloaded_loop_pointer_and_drops_phantom_arg() {
        let src = r#"f32 func_8022ADA8(f32, f32, u8 *);

s32 func_802DA46C(void *arg0, f32 arg1, f32 arg2) {
    f32 sp54[3];
    f32 temp_fs0;
    f32 temp_fs1;
    s32 var_s0;
    u8 *temp_v0;
    u8 *var_a0;
    u8 *temp_v0_2;
    u8 *temp_v0_3;

    temp_v0 = *(u8 **)((s8 *)arg0 + 0x70);
    if (temp_v0 == NULL) {
        return 0;
    }
    var_s0 = 0;
    temp_fs1 = *(f32 *)arg0 * 0.5f;
    var_a0 = temp_v0;
    if ((s32) *temp_v0 > 0) {
        do {
            temp_v0_2 = var_a0 + (var_s0 * 0x90);
            temp_v0_3 = temp_v0_2 + 0x14;
            if (arg0 != temp_v0_3) {
                sp54[1] = *(f32 *)(temp_v0_3 + 0x5C);
                sp54[0] = *(f32 *)(temp_v0_3 + 0x60);
                temp_fs0 = *(f32 *)temp_v0_3 * 0.5f;
                if (func_8022ADA8(sp54[1] - arg1, sp54[0] - arg2, var_a0) < (temp_fs1 + temp_fs0)) {
                    return 1;
                }
            }
            var_a0 = *(u8 **)((s8 *)arg0 + 0x70);
            var_s0 = (var_s0 + 1) & 0xFF;
        } while (var_s0 < (s32) *var_a0);
    }
    return 0;
}
"#;
        let out = variants(&cs(src), &cs("func_802DA46C"));
        assert_eq!(out.len(), 2);
        assert_eq!(to_string(&out[0].0), "param_a0_carrier_reuse");
        let combined = to_string(&out[0].1);
        assert!(combined.contains("f32 func_8022ADA8(f32, f32);"));
        assert!(combined.contains("void *__repair_self;"));
        assert!(combined.contains("__repair_self = arg0;"));
        assert!(combined.contains("arg0 = temp_v0;"));
        assert!(combined.contains("func_8022ADA8(sp54[1] - arg1, sp54[0] - arg2)"));
        assert!(!combined.contains("var_a0"));
    }

    #[test]
    fn skips_when_local_not_reloaded_in_loop() {
        let src = r#"s32 f(void *arg0) {
    u8 *p;
    p = *(u8 **)((s8 *)arg0 + 0x10);
    if (p == NULL) {
        return 0;
    }
    return *p;
}
"#;
        let out = variants(&cs(src), &cs("f"));
        assert!(out.is_empty());
    }
}
