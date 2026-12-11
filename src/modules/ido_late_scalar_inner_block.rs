//! Rust-only repair: move late-used non-spilled scalar locals into a newly opened inner block
//! `{ ... }` starting at their first top-level statement, optionally stripping write-only dead
//! stores and single-assignment literal locals in the same step.
//!
//! ```text
//! void f(f32 a, f32 b, f32 c, f32 *out) {          void f(f32 a, f32 b, f32 c, f32 *out) {
//!   f32 __repair_fzero;                              f32 sy, cz, cy, sx, cx, sz;
//!   f32 sp4C;                                        if (a == 0.0f) { ... } else { ... }
//!   f32 t4, sy, t5, cz, cy, sx, cx, sz;              if (b == 0.0f) { ... } else { ... }
//!   __repair_fzero = 0.0f;                   ->      {
//!   if (a == 0.0f) { ... } else { ... }                f32 t4;
//!   if (b == 0.0f) { ... } else { ... }                f32 t5;
//!   if (c == 0.0f) { ... } else {                      if (c == 0.0f) { ... } else { ... }
//!     sp4C = cy; ...                                   ...
//!   }                                                }
//!   ...                                            }
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, a 116-instruction Euler rotation-matrix builder in an N64
//! flight-combat game, score 12 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, every
//! top-level declared scalar local reserves a 4-byte stack frame slot even when kept in a register,
//! whereas register-kept scalar locals declared inside an inner block `{ ... }` do not reserve
//! outer frame slots. Stripping the dead-store (`sp4C`) and literal (`__repair_fzero`) locals alone
//! only shrinks the frame from `0x68` to `0x60` (still score 12), and moving the late-used
//! non-call-assigned locals (`t4`, `t5`) into an inner block starting at their first top-level
//! statement shrinks the frame by the remaining 8 bytes (`0x60` -> `0x58`, score 0) while leaving
//! every instruction, register, and spill offset identical.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_late_scalar_inner_block";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn is_ident(s: &str) -> bool {
    let bytes = s.as_bytes();
    !bytes.is_empty()
        && (bytes[0].is_ascii_alphabetic() || bytes[0] == b'_')
        && bytes.iter().all(|&b| is_ident_char(b))
}

fn is_scalar_type(ty: &str) -> bool {
    matches!(
        ty.trim(),
        "f32"
            | "float"
            | "s32"
            | "u32"
            | "int"
            | "unsigned"
            | "unsigned int"
            | "s16"
            | "u16"
            | "s8"
            | "u8"
    )
}

#[derive(Clone, Debug)]
struct ScalarDecl {
    line_idx: usize,
    indent: String,
    line: String,
    name: String,
}

fn parse_scalar_decl(line_idx: usize, line: &str) -> Option<ScalarDecl> {
    let trimmed = line.trim();
    if !trimmed.ends_with(';')
        || trimmed.contains('=')
        || trimmed.contains(',')
        || trimmed.contains('[')
        || trimmed.contains('(')
        || trimmed.contains('*')
    {
        return None;
    }
    let body = trimmed[..trimmed.len() - 1].trim();
    let name_start = body
        .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .map_or(0, |i| i + 1);
    let name = &body[name_start..];
    if !is_ident(name) {
        return None;
    }
    let ty = body[..name_start].trim();
    if !is_scalar_type(ty) {
        return None;
    }
    let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
    Some(ScalarDecl {
        line_idx,
        indent,
        line: line.to_string(),
        name: name.to_string(),
    })
}

/// Find all standalone identifier occurrences of `ident` in `text`, skipping `->ident` / `.ident`.
fn ident_positions(text: &str, ident: &str) -> Vec<usize> {
    let bytes = text.as_bytes();
    let nb = ident.as_bytes();
    if nb.is_empty() || nb.len() > bytes.len() {
        return vec![];
    }
    let mut out = Vec::new();
    let mut i = 0;
    while i + nb.len() <= bytes.len() {
        if &bytes[i..i + nb.len()] == nb {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_ok = i + nb.len() == bytes.len() || !is_ident_char(bytes[i + nb.len()]);
            let member_ok = if i > 0 && bytes[i - 1] == b'.' {
                false
            } else if i >= 2 && bytes[i - 2] == b'-' && bytes[i - 1] == b'>' {
                false
            } else {
                true
            };
            if before_ok && after_ok && member_ok {
                out.push(i);
                i += nb.len();
                continue;
            }
        }
        i += 1;
    }
    out
}

fn replace_ident(text: &str, ident: &str, replacement: &str) -> String {
    let positions = ident_positions(text, ident);
    if positions.is_empty() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut prev = 0;
    for pos in positions {
        out.push_str(&text[prev..pos]);
        out.push_str(replacement);
        prev = pos + ident.len();
    }
    out.push_str(&text[prev..]);
    out
}

fn is_address_taken(text: &str, ident: &str) -> bool {
    let bytes = text.as_bytes();
    for pos in ident_positions(text, ident) {
        let mut j = pos;
        while j > 0 && (bytes[j - 1] == b' ' || bytes[j - 1] == b'\t') {
            j -= 1;
        }
        if j > 0 && bytes[j - 1] == b'&' && (j < 2 || bytes[j - 2] != b'&') {
            return true;
        }
    }
    false
}

fn is_numeric_literal(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let t = t.strip_prefix('-').unwrap_or(t);
    let bytes = t.as_bytes();
    if bytes.is_empty() || !bytes[0].is_ascii_digit() {
        return false;
    }
    bytes
        .iter()
        .all(|&b| b.is_ascii_hexdigit() || matches!(b, b'.' | b'x' | b'X' | b'f' | b'F' | b'u' | b'U' | b'l' | b'L'))
}

/// Check if `line` is a standalone simple assignment `name = rhs;` (no compound op, no parens
/// around calls when `forbid_call` is true).
fn parse_simple_assign<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let t = line.trim();
    let rest = t.strip_prefix(name)?;
    if rest.as_bytes().first().is_some_and(|&b| is_ident_char(b)) {
        return None;
    }
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=')?;
    if rest.starts_with('=') {
        return None;
    }
    let rhs = rest.trim_start().strip_suffix(';')?;
    Some(rhs.trim())
}

/// True if `ident` appears on the LHS of an assignment whose RHS contains a function call `(`
/// (excluding simple casts like `(f32)`).
fn is_assigned_from_call(body: &str, ident: &str) -> bool {
    for line in body.lines() {
        if let Some(rhs) = parse_simple_assign(line, ident) {
            // Heuristic: an identifier immediately followed by `(` indicates a call.
            let b = rhs.as_bytes();
            for i in 1..b.len() {
                if b[i] == b'(' && is_ident_char(b[i - 1]) {
                    return true;
                }
            }
        }
    }
    false
}

/// Strip write-only dead-store locals (e.g. `sp4C = var_fa1;`) and single-assignment numeric
/// literal locals (e.g. `__repair_fzero = 0.0f;`) from a function body.
/// Returns `(cleaned_body, changed)`.
fn strip_dead_and_literal_locals(body: &str) -> (String, bool) {
    let Some((lines, decl_start, decl_end)) = declaration_block(body) else {
        return (body.to_string(), false);
    };
    let decls: Vec<ScalarDecl> = (decl_start..decl_end)
        .filter_map(|i| parse_scalar_decl(i, &lines[i]))
        .collect();
    if decls.is_empty() {
        return (body.to_string(), false);
    }

    let mut drop_decl_lines: HashSet<usize> = HashSet::new();
    let mut drop_stmt_lines: HashSet<usize> = HashSet::new();
    let mut literal_inlines: Vec<(String, String)> = Vec::new();

    let stmt_text: String = lines[decl_end..].concat();

    for d in &decls {
        if is_address_taken(&stmt_text, &d.name) {
            continue;
        }
        let mut assign_lines: Vec<(usize, String)> = Vec::new();
        let mut total_mentions = 0usize;
        let mut non_simple_use = false;

        for (idx, line) in lines.iter().enumerate().skip(decl_end) {
            let count = ident_positions(line, &d.name).len();
            if count == 0 {
                continue;
            }
            total_mentions += count;
            if let Some(rhs) = parse_simple_assign(line, &d.name) {
                if count == 1 {
                    assign_lines.push((idx, rhs.to_string()));
                } else {
                    non_simple_use = true;
                }
            } else {
                non_simple_use = true;
            }
        }

        // Case 1: write-only local (every mention is a simple pure assignment `name = rhs;`).
        if !assign_lines.is_empty() && !non_simple_use && total_mentions == assign_lines.len() {
            let pure = assign_lines.iter().all(|(_, rhs)| {
                let b = rhs.as_bytes();
                !b.windows(2).any(|w| is_ident_char(w[0]) && w[1] == b'(')
                    && !rhs.contains("++")
                    && !rhs.contains("--")
            });
            if pure {
                drop_decl_lines.insert(d.line_idx);
                for (idx, _) in assign_lines {
                    drop_stmt_lines.insert(idx);
                }
                continue;
            }
        }

        // Case 2: single-assignment numeric literal local (e.g. `__repair_fzero = 0.0f;`),
        // never reassigned, assigned at top level right before other uses.
        if assign_lines.len() == 1 && is_numeric_literal(&assign_lines[0].1) {
            let (assign_idx, ref lit) = assign_lines[0];
            // Ensure no other line writes to `d.name` (e.g. `name =`, `name +=`, `name++`).
            let other_write = lines.iter().enumerate().skip(decl_end).any(|(idx, line)| {
                if idx == assign_idx {
                    return false;
                }
                for pos in ident_positions(line, &d.name) {
                    let after = line[pos + d.name.len()..].trim_start();
                    if (after.starts_with('=') && !after.starts_with("=="))
                        || after.starts_with("+=")
                        || after.starts_with("-=")
                        || after.starts_with("*=")
                        || after.starts_with("/=")
                        || after.starts_with("++")
                        || after.starts_with("--")
                    {
                        return true;
                    }
                }
                false
            });
            // Ensure the assignment is at brace depth 1 (not inside an if/else branch).
            let mut depth = 0i32;
            for line in &lines[..assign_idx] {
                for ch in line.chars() {
                    if ch == '{' {
                        depth += 1;
                    } else if ch == '}' {
                        depth -= 1;
                    }
                }
            }
            if !other_write && depth == 1 {
                drop_decl_lines.insert(d.line_idx);
                drop_stmt_lines.insert(assign_idx);
                literal_inlines.push((d.name.clone(), lit.clone()));
            }
        }
    }

    if drop_decl_lines.is_empty() {
        return (body.to_string(), false);
    }

    let mut out = String::with_capacity(body.len());
    for (idx, line) in lines.iter().enumerate() {
        if drop_decl_lines.contains(&idx) || drop_stmt_lines.contains(&idx) {
            continue;
        }
        let mut s = line.clone();
        if idx >= decl_end {
            for (name, lit) in &literal_inlines {
                s = replace_ident(&s, name, lit);
            }
        }
        out.push_str(&s);
    }
    (out, true)
}

/// Group lines `[decl_end..close_idx)` into top-level statement ranges `(start_line, end_line)`.
/// Keeps `else` / `else if` attached to its preceding `if` statement.
fn top_level_statements(lines: &[String], decl_end: usize, close_idx: usize) -> Vec<(usize, usize)> {
    let mut stmts: Vec<(usize, usize)> = Vec::new();
    let mut i = decl_end;
    let mut depth = 0i32;

    while i < close_idx {
        if lines[i].trim().is_empty() {
            i += 1;
            continue;
        }
        let start = i;
        let mut saw_content = false;
        while i < close_idx {
            let t = lines[i].trim();
            if !t.is_empty() {
                saw_content = true;
            }
            for ch in lines[i].chars() {
                if ch == '{' {
                    depth += 1;
                } else if ch == '}' {
                    depth -= 1;
                }
            }
            i += 1;
            if depth == 0 && saw_content {
                // If the line ends with `)` (e.g. `if (cond)` on its own line before `{`), keep going.
                if t.ends_with(';') || t.ends_with('}') {
                    // Check if the next non-empty line starts with `else` or `while`.
                    let mut next = i;
                    while next < close_idx && lines[next].trim().is_empty() {
                        next += 1;
                    }
                    if next < close_idx {
                        let nt = lines[next].trim();
                        if nt.starts_with("else")
                            && nt
                                .as_bytes()
                                .get(4)
                                .is_none_or(|&b| !is_ident_char(b))
                        {
                            i = next;
                            continue;
                        }
                    }
                    break;
                }
            }
        }
        stmts.push((start, i));
    }
    stmts
}

/// Propose inner-block-scoped variants for `body` (one function's text).
fn propose_inner_blocks(body: &str, out: &mut Vec<String>, seen: &mut HashSet<String>) {
    if body.contains("goto ") || body.contains("asm(") || body.contains("__asm") {
        return;
    }
    let Some((lines, decl_start, decl_end)) = declaration_block(body) else {
        return;
    };
    let Some(close_idx) = lines.iter().rposition(|l| l.trim() == "}") else {
        return;
    };
    if close_idx <= decl_end {
        return;
    }

    let decls: Vec<ScalarDecl> = (decl_start..decl_end)
        .filter_map(|i| parse_scalar_decl(i, &lines[i]))
        .collect();
    if decls.len() < 3 {
        return;
    }

    let stmts = top_level_statements(&lines, decl_end, close_idx);
    if stmts.len() < 2 {
        return;
    }

    let stmt_texts: Vec<String> = stmts
        .iter()
        .map(|&(a, b)| lines[a..b].concat())
        .collect();
    let full_stmt_text = stmt_texts.concat();

    // Map each scalar local to its first top-level statement index (if > 0 and not address-taken).
    let mut by_first_stmt: Vec<(usize, Vec<usize>)> = Vec::new();
    for (di, d) in decls.iter().enumerate() {
        if is_address_taken(&full_stmt_text, &d.name) {
            continue;
        }
        let first = stmt_texts
            .iter()
            .position(|st| !ident_positions(st, &d.name).is_empty());
        let Some(k) = first else {
            continue;
        };
        if k == 0 {
            continue;
        }
        if let Some((_, list)) = by_first_stmt.iter_mut().find(|(sk, _)| *sk == k) {
            list.push(di);
        } else {
            by_first_stmt.push((k, vec![di]));
        }
    }

    if by_first_stmt.is_empty() {
        return;
    }
    // Prefer later cut points first (tightest inner scope).
    by_first_stmt.sort_by(|a, b| b.0.cmp(&a.0));

    let emit = |chosen: &[usize], cut_stmt: usize, out: &mut Vec<String>, seen: &mut HashSet<String>| {
        if chosen.is_empty() || out.len() >= LIMIT {
            return;
        }
        let chosen_lines: HashSet<usize> = chosen.iter().map(|&di| decls[di].line_idx).collect();
        let cut_line = stmts[cut_stmt].0;
        let indent = &decls[chosen[0]].indent;

        let mut cand = String::with_capacity(body.len() + 64);
        for (idx, line) in lines.iter().enumerate() {
            if chosen_lines.contains(&idx) {
                continue;
            }
            if idx == cut_line {
                cand.push_str(indent);
                cand.push_str("{\n");
                for &di in chosen {
                    cand.push_str("  ");
                    cand.push_str(&decls[di].line);
                }
            }
            if idx >= cut_line && idx < close_idx {
                cand.push_str("  ");
                cand.push_str(line);
            } else {
                if idx == close_idx {
                    cand.push_str(indent);
                    cand.push_str("}\n");
                }
                cand.push_str(line);
            }
        }
        if seen.insert(cand.clone()) {
            out.push(cand);
        }
    };

    for (k, group) in &by_first_stmt {
        if out.len() >= LIMIT {
            break;
        }
        let non_call: Vec<usize> = group
            .iter()
            .copied()
            .filter(|&di| !is_assigned_from_call(&full_stmt_text, &decls[di].name))
            .collect();

        // 1. Non-call-assigned subset of locals first used at `k` (most likely register-kept).
        if !non_call.is_empty() && non_call.len() < group.len() {
            emit(&non_call, *k, out, seen);
        }
        // 2. All locals first used at `k`.
        emit(group, *k, out, seen);

        // 3. Pairs within `group` when `group` has 3..=6 locals (an IDO 8-byte frame excess is 2 locals).
        if group.len() >= 3 && group.len() <= 6 {
            for a in 0..group.len() {
                for b in (a + 1)..group.len() {
                    emit(&[group[a], group[b]], *k, out, seen);
                }
            }
        }
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[start..end].iter().collect();
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();

    let mut bodies: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(body.clone());

    // First try after stripping dead-store and literal locals (combined step).
    let (cleaned, changed) = strip_dead_and_literal_locals(&body);
    if changed {
        propose_inner_blocks(&cleaned, &mut bodies, &mut seen);
    }
    // Also try directly on the original body.
    propose_inner_blocks(&body, &mut bodies, &mut seen);

    let fam = cs(FAMILY);
    bodies
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut full = String::with_capacity(prefix.len() + b.len() + suffix.len());
            full.push_str(&prefix);
            full.push_str(&b);
            full.push_str(&suffix);
            (fam.clone(), cs(&full))
        })
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_late_scalar_inner_block.variants" => {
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
    fn strips_dead_and_literal_locals_and_scopes_late_scalars() {
        let src = "\
f32 trig(f32);
extern f32 K0;
extern f32 K1;
extern f32 K2;
void build_rot(f32 arg0, f32 arg1, f32 arg2, void *arg3)
{
  f32 __repair_fzero;
  f32 sp4C;
  f32 var_ft4;
  f32 var_fs1;
  f32 var_ft5;
  f32 var_fa0;
  f32 var_fa1;
  f32 var_fs3;
  f32 var_fs2;
  f32 var_fv1;
  __repair_fzero = 0.0f;
  if (arg0 == 0.0f)
  {
    var_fs2 = 1.0f;
    var_fs3 = __repair_fzero;
  }
  else
  {
    var_fs3 = trig(arg0);
    var_fs2 = trig(arg0 + K0);
  }
  if (arg1 == 0.0f)
  {
    var_fs1 = __repair_fzero;
    var_fa1 = 1.0f;
  }
  else
  {
    var_fs1 = trig(arg1);
    var_fa1 = trig(arg1 + K1);
  }
  if (arg2 == 0.0f)
  {
    var_fv1 = __repair_fzero;
    var_fa0 = 1.0f;
    var_ft4 = __repair_fzero;
    var_ft5 = var_fs1;
  }
  else
  {
    sp4C = var_fa1;
    var_fv1 = trig(arg2);
    var_fa0 = trig(arg2 + K2);
    var_ft4 = var_fv1 * var_fs1;
    var_ft5 = var_fa0 * var_fs1;
  }
  *((f32 *) (((char *) arg3) + 0)) = (var_fa0 * var_fs2) - (var_ft4 * var_fs3);
  *((f32 *) (((char *) arg3) + 4)) = (var_fv1 * var_fs2) + (var_ft5 * var_fs3);
}
";
        let res = variants(&cs(src), &cs("build_rot"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f.iter().collect::<String>() == FAMILY));
        let first: String = res[0].1.iter().collect();
        assert!(!first.contains("__repair_fzero"));
        assert!(!first.contains("sp4C"));
        assert!(
            first.contains("  {\n    f32 var_ft4;\n    f32 var_ft5;\n    if (arg2 == 0.0f)"),
            "expected var_ft4 and var_ft5 moved into inner block before if (arg2 == 0.0f):\n{first}"
        );
    }

    #[test]
    fn ignores_function_with_all_locals_used_in_first_statement() {
        let src = "\
void f(f32 a, f32 *out) {
  f32 x;
  f32 y;
  f32 z;
  x = a + 1.0f;
  y = x * 2.0f;
  z = y + x;
  *out = z;
}
";
        // y and z are used after stmt 0, so variants should be produced;
        // test a function where all locals appear in stmt 0.
        let src2 = "\
void g(f32 a, f32 *out) {
  f32 x;
  f32 y;
  f32 z;
  if (a > 0.0f) { x = 1.0f; y = 2.0f; z = 3.0f; }
  *out = x + y + z;
}
";
        let _ = src;
        assert!(variants(&cs(src2), &cs("g")).is_empty());
    }
}
