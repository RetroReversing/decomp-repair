//! Rust-only repair: eliminate a read-before-overwrite temporary (`tmp = SRC; SRC = VAL; ...; DST = tmp;`)
//! by rewriting the block to `...; DST = SRC; SRC = VAL;` (or `DST = SRC; SRC = VAL; ...;`),
//! optionally dropping a redundant `& 0xFFFFFFFFFFFFFFFFu` mask and reusing the freed local for an
//! enclosing `if (call(...) ...)` guard condition so the stack frame size stays unchanged.
//!
//! Under IDO `-O2`, saving an old struct field into another field before overwriting it alongside
//! independent stores (e.g. `p->x = 0.0f; p->y = 0.0f; p->prev = p->cur; p->cur = 0;`) schedules
//! `lw $t8, cur(p); sw $zero, cur(p); swc1 ...; sw $t8, prev(p)`. m2c decompiles that literally
//! with a local `temp_t8 = p->cur; p->cur = 0; ...; p->prev = temp_t8;`, which puts `temp_t8` in
//! a named local (shifting register allocation across the rest of the function) and blocks naive
//! temporary inlining because `p->cur = 0` sits between the load and the store.
//! Rewriting `func_80231848` in `aero-fighters-assaul` closes it from score 110 to 0 in one step.
use std::collections::HashSet;

use super::aero_text::match_close;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "read_before_overwrite_temp_inline",
    families: &[
        "read_before_overwrite_temp_inline",
        "read_before_overwrite_temp_inline_reuse_guard_call",
    ],
    needs: &["source", "name"],
    order: 75,
    lanes: &["draft", "beam", "local"],
    archs: &["any"],
    directives: false,
    sdk: false,
};

const FAMILY_PLAIN: &str = "read_before_overwrite_temp_inline";
const FAMILY_REUSE: &str = "read_before_overwrite_temp_inline_reuse_guard_call";
const MAX_CHILDREN: usize = 8;

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn esc_str(s: &str) -> String {
    escape(&cs(s)).iter().collect()
}

fn strip_outer_parens(s: &str) -> &str {
    let mut t = s.trim();
    loop {
        if !(t.starts_with('(') && t.ends_with(')')) {
            break;
        }
        let mut depth = 0i32;
        let mut wraps = true;
        for (i, ch) in t.char_indices() {
            match ch {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 && i + ch.len_utf8() < t.len() {
                        wraps = false;
                        break;
                    }
                }
                _ => {}
            }
        }
        if wraps {
            t = t[1..t.len() - 1].trim();
        } else {
            break;
        }
    }
    t
}

fn norm_expr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in strip_outer_parens(s).chars() {
        if !ch.is_whitespace() {
            out.push(ch);
        }
    }
    out
}

/// Strip a trailing `& 0xFFFFFFFFFFFFFFFFu` (all-ones 64-bit no-op mask) if present.
fn strip_all_ones_mask(rhs: &str) -> String {
    let mask_re = re(r"^(.*?)\s*&\s*0[xX][fF]{16}[uUlL]*\s*$");
    let rhs_cs = cs(rhs.trim());
    if let Some(m) = mask_re.match_at(&rhs_cs, 0) {
        let inner = to_string(group(&rhs_cs, &m, 1));
        strip_outer_parens(&inner).to_string()
    } else {
        strip_outer_parens(rhs).to_string()
    }
}

fn contains_ident(haystack: &str, ident: &str) -> bool {
    let pat = re(&format!(r"\b{}\b", esc_str(ident)));
    let h = cs(haystack);
    pat.search(&h, 0).is_some()
}

fn count_ident(slice: &[char], start: usize, end: usize, ident: &str) -> usize {
    let pat = re(&format!(r"\b{}\b", esc_str(ident)));
    finditer(&pat, slice, start, end).len()
}

/// Split a top-level statement list inside a `{ ... }` block into `(abs_start, abs_end, indent, text)` spans.
fn top_level_statements(clean: &[char], open_brace: usize, close_brace: usize) -> Vec<(usize, usize, String, String)> {
    let mut out = vec![];
    let mut i = open_brace + 1;
    while i < close_brace {
        // Skip whitespace/newlines to find statement start
        let line_start = i;
        while i < close_brace && clean[i].is_whitespace() {
            i += 1;
        }
        if i >= close_brace {
            break;
        }
        // Compute indentation from the last newline before i
        let mut nl = i;
        while nl > line_start && clean[nl - 1] != '\n' {
            nl -= 1;
        }
        let indent: String = clean[nl..i].iter().collect();

        // Walk to matching `;` or `}` at depth 0
        let stmt_start = i;
        let mut paren = 0i32;
        let mut bracket = 0i32;
        let mut brace = 0i32;
        let mut stmt_end = None;
        while i < close_brace {
            match clean[i] {
                '(' => paren += 1,
                ')' => paren -= 1,
                '[' => bracket += 1,
                ']' => bracket -= 1,
                '{' => brace += 1,
                '}' => {
                    brace -= 1;
                    if brace == 0 && paren == 0 && bracket == 0 {
                        stmt_end = Some(i + 1);
                        i += 1;
                        break;
                    }
                }
                ';' if paren == 0 && bracket == 0 && brace == 0 => {
                    stmt_end = Some(i + 1);
                    i += 1;
                    break;
                }
                _ => {}
            }
            i += 1;
        }
        if let Some(end) = stmt_end {
            let txt: String = clean[stmt_start..end].iter().collect();
            out.push((nl, end, indent, txt));
        }
    }
    out
}

/// Parse a simple assignment `LHS = RHS;` (excluding `==`, `!=`, `<=`, `>=`, `+=`, etc.).
fn parse_simple_assign(stmt: &str) -> Option<(String, String)> {
    let trimmed = stmt.trim();
    if !trimmed.ends_with(';') || trimmed.contains('{') || trimmed.contains('}') {
        return None;
    }
    // Reject control-flow keywords at start
    for kw in ["if", "else", "for", "while", "do", "switch", "return", "goto", "case", "break", "continue"] {
        if let Some(rest) = trimmed.strip_prefix(kw) {
            if rest.is_empty() || !rest.chars().next().unwrap().is_alphanumeric() && !rest.starts_with('_') {
                return None;
            }
        }
    }
    let body = &trimmed[..trimmed.len() - 1];
    let bytes = body.as_bytes();
    let mut paren = 0i32;
    let mut bracket = 0i32;
    let mut eq_pos = None;
    let mut idx = 0;
    while idx < bytes.len() {
        match bytes[idx] {
            b'(' => paren += 1,
            b')' => paren -= 1,
            b'[' => bracket += 1,
            b']' => bracket -= 1,
            b'=' if paren == 0 && bracket == 0 => {
                let prev = if idx > 0 { bytes[idx - 1] } else { 0 };
                let next = if idx + 1 < bytes.len() { bytes[idx + 1] } else { 0 };
                if next == b'=' {
                    idx += 2;
                    continue;
                }
                if matches!(prev, b'!' | b'<' | b'>' | b'+' | b'-' | b'*' | b'/' | b'%' | b'&' | b'|' | b'^') {
                    return None;
                }
                eq_pos = Some(idx);
                break;
            }
            _ => {}
        }
        idx += 1;
    }
    let eq = eq_pos?;
    let lhs = body[..eq].trim().to_string();
    let rhs = body[eq + 1..].trim().to_string();
    if lhs.is_empty() || rhs.is_empty() {
        return None;
    }
    Some((lhs, rhs))
}

fn is_pure_store_stmt(stmt: &str) -> bool {
    let Some((lhs, rhs)) = parse_simple_assign(stmt) else {
        return false;
    };
    // Avoid statements with function calls in RHS or LHS (simple heuristic: identifier followed by `(`)
    let call_re = re(&format!(r"\b{IDENT}\s*\("));
    let rhs_cs = cs(&rhs);
    if call_re.search(&rhs_cs, 0).is_some() {
        return false;
    }
    let lhs_cs = cs(&lhs);
    if call_re.search(&lhs_cs, 0).is_some() {
        return false;
    }
    true
}

/// Find a single-variable local declaration line for `ident` inside `[fn_open, fn_end)`.
/// Returns `(line_start, line_end_including_newline)`.
fn find_local_decl(clean: &[char], fn_open: usize, fn_end: usize, ident: &str) -> Option<(usize, usize)> {
    let decl_re = re(&format!(
        r"(?m)^[ \t]*(?:(?:unsigned|signed|const|volatile|register|static|struct|union|enum)\s+)*{IDENT}(?:\s*\*+|\s+){}\s*;\s*\r?\n?",
        esc_str(ident)
    ));
    let m = decl_re.search(clean, fn_open)?;
    let (s, e) = (m[0].unwrap(), m[1].unwrap());
    if e > fn_end {
        return None;
    }
    Some((s, e))
}

/// If `open_brace` is immediately preceded by `if (<cond>)`, return `(if_line_start, if_indent, cond_start, cond_end)`.
fn enclosing_if_cond(clean: &[char], open_brace: usize) -> Option<(usize, String, usize, usize)> {
    // Walk backwards over whitespace from open_brace
    let mut p = open_brace;
    while p > 0 && clean[p - 1].is_whitespace() {
        p -= 1;
    }
    if p == 0 || clean[p - 1] != ')' {
        return None;
    }
    let close_paren = p - 1;
    // Match backwards to `(`
    let mut depth = 0i32;
    let mut open_paren = None;
    let mut q = close_paren;
    loop {
        match clean[q] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open_paren = Some(q);
                    break;
                }
            }
            _ => {}
        }
        if q == 0 {
            break;
        }
        q -= 1;
    }
    let open_paren = open_paren?;
    // Check `if` immediately before `(`
    let mut r = open_paren;
    while r > 0 && clean[r - 1].is_whitespace() {
        r -= 1;
    }
    if r < 2 || clean[r - 2] != 'i' || clean[r - 1] != 'f' {
        return None;
    }
    let if_pos = r - 2;
    if if_pos > 0 && (clean[if_pos - 1].is_alphanumeric() || clean[if_pos - 1] == '_') {
        return None;
    }
    let mut line_start = if_pos;
    while line_start > 0 && clean[line_start - 1] != '\n' {
        line_start -= 1;
    }
    let indent: String = clean[line_start..if_pos].iter().collect();
    if !indent.chars().all(|c| c == ' ' || c == '\t') {
        return None;
    }
    Some((line_start, indent, open_paren + 1, close_paren))
}

/// Find the first top-level call expression `callee(args)` inside `cond[start..end]`.
/// Returns `(abs_call_start, abs_call_end, call_text)`.
fn find_first_call_in_cond(clean: &[char], start: usize, end: usize) -> Option<(usize, usize, String)> {
    let call_re = re(&format!(r"\b({IDENT})\s*\("));
    for m in finditer(&call_re, clean, start, end) {
        let callee = to_string(group(clean, &m, 1));
        if matches!(
            callee.as_str(),
            "sizeof" | "if" | "while" | "for" | "switch" | "return"
        ) {
            continue;
        }
        let call_start = m[0].unwrap();
        let open_paren = m[1].unwrap() - 1;
        let Some(close_paren) = match_close(clean, open_paren) else {
            continue;
        };
        if close_paren < end {
            let call_text: String = clean[call_start..=close_paren].iter().collect();
            return Some((call_start, close_paren + 1, call_text));
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let ident_re = re(&format!(r"^{IDENT}$"));

    let mut out = vec![];
    let mut seen = HashSet::new();
    let mut push = |family: &str, cand: Vec<char>| {
        if out.len() < MAX_CHILDREN && cand != source && seen.insert(cand.clone()) {
            out.push((cs(family), cand));
        }
    };

    // Scan every `{ ... }` block inside the function body (including the function body itself)
    let mut pos = part.opening;
    while pos < part.end {
        if clean[pos] != '{' {
            pos += 1;
            continue;
        }
        let Some(close) = match_close(clean, pos) else {
            pos += 1;
            continue;
        };
        if close > part.end {
            pos += 1;
            continue;
        }

        let stmts = top_level_statements(clean, pos, close);
        for i in 0..stmts.len() {
            let Some((tmp_name, raw_rhs)) = parse_simple_assign(&stmts[i].3) else {
                continue;
            };
            let tmp_cs = cs(&tmp_name);
            if ident_re.match_at(&tmp_cs, 0).is_none() {
                continue;
            }
            if i + 2 >= stmts.len() {
                continue;
            }
            let Some((clob_lhs, clob_rhs)) = parse_simple_assign(&stmts[i + 1].3) else {
                continue;
            };
            let clean_src = strip_all_ones_mask(&raw_rhs);
            if norm_expr(&clean_src) != norm_expr(&clob_lhs) {
                continue;
            }
            if contains_ident(&clob_rhs, &tmp_name) {
                continue;
            }

            // Scan forward for `DST = tmp;` with only pure independent stores in between
            let mut match_j = None;
            for j in (i + 2)..stmts.len() {
                let Some((dst_lhs, dst_rhs)) = parse_simple_assign(&stmts[j].3) else {
                    break;
                };
                // Check if RHS is `tmp` (optionally cast, e.g. `(s32) tmp`)
                let dst_rhs_clean = strip_outer_parens(&dst_rhs);
                if dst_rhs_clean == tmp_name {
                    if norm_expr(&dst_lhs) != norm_expr(&clob_lhs) && !contains_ident(&dst_lhs, &tmp_name) {
                        match_j = Some((j, dst_lhs));
                    }
                    break;
                }
                // Otherwise, must be a pure independent store not touching tmp or src
                if !is_pure_store_stmt(&stmts[j].3)
                    || contains_ident(&stmts[j].3, &tmp_name)
                    || norm_expr(&dst_lhs) == norm_expr(&clob_lhs)
                    || norm_expr(&dst_rhs) == norm_expr(&clob_lhs)
                {
                    break;
                }
            }
            let Some((j, dst_lhs)) = match_j else {
                continue;
            };

            // Verify `tmp` is a local variable declared in this function and used ONLY in:
            // its declaration (1) + stmts[i] (1) + stmts[j] (1) = 3 occurrences total in function.
            let Some(decl_span) = find_local_decl(clean, part.opening, part.end, &tmp_name) else {
                continue;
            };
            // Ensure `tmp` is not a parameter (no occurrence in signature before opening brace)
            let mut sig_start = part.opening;
            while sig_start > 0 && clean[sig_start - 1] != ';' && clean[sig_start - 1] != '}' {
                sig_start -= 1;
            }
            if count_ident(clean, sig_start, part.opening, &tmp_name) > 0 {
                continue;
            }
            if count_ident(clean, part.opening, part.end, &tmp_name) != 3 {
                continue;
            }

            // Ensure independent middle stores don't touch `dst_lhs` either
            let dst_norm = norm_expr(&dst_lhs);
            let mut mid_ok = true;
            for k in (i + 2)..j {
                if let Some((ml, mr)) = parse_simple_assign(&stmts[k].3) {
                    if norm_expr(&ml) == dst_norm || norm_expr(&mr) == dst_norm {
                        mid_ok = false;
                        break;
                    }
                }
            }
            if !mid_ok {
                continue;
            }

            let indent = &stmts[i].2;
            let span_start = stmts[i].0;
            let span_end = stmts[j].1;
            let dst_copy = format!("{indent}{dst_lhs} = {clean_src};");
            let clob_stmt = format!("{indent}{clob_lhs} = {clob_rhs};");
            let mid_lines: Vec<String> = ((i + 2)..j)
                .map(|k| format!("{}{}", stmts[k].2, stmts[k].3))
                .collect();

            // After-order: middle independent stores first, then `DST = SRC;`, then `SRC = VAL;`
            let mut after_parts = mid_lines.clone();
            after_parts.push(dst_copy.clone());
            after_parts.push(clob_stmt.clone());
            let after_text = after_parts.join("\n");

            // Before-order: `DST = SRC;`, then `SRC = VAL;`, then middle independent stores
            let mut before_parts = vec![dst_copy, clob_stmt];
            before_parts.extend(mid_lines.iter().cloned());
            let before_text = before_parts.join("\n");

            // Variant 1: reuse `tmp` for enclosing `if (call(...) ...)` guard condition (keeps frame size)
            if let Some((if_line_start, if_indent, cond_start, cond_end)) = enclosing_if_cond(clean, pos) {
                if let Some((call_start, call_end, call_text)) = find_first_call_in_cond(clean, cond_start, cond_end) {
                    let assign_call = cs(&format!("{if_indent}{tmp_name} = {call_text};\n"));
                    let edits_after = vec![
                        (if_line_start, if_line_start, assign_call.clone()),
                        (call_start, call_end, cs(&tmp_name)),
                        (span_start, span_end, cs(&after_text)),
                    ];
                    push(FAMILY_REUSE, edit(source, &edits_after));
                    if !mid_lines.is_empty() {
                        let edits_before = vec![
                            (if_line_start, if_line_start, assign_call),
                            (call_start, call_end, cs(&tmp_name)),
                            (span_start, span_end, cs(&before_text)),
                        ];
                        push(FAMILY_REUSE, edit(source, &edits_before));
                    }
                }
            }

            // Variant 2: drop `tmp` declaration and rewrite the block
            push(
                FAMILY_PLAIN,
                edit(
                    source,
                    &[
                        (decl_span.0, decl_span.1, vec![]),
                        (span_start, span_end, cs(&after_text)),
                    ],
                ),
            );
            if !mid_lines.is_empty() {
                push(
                    FAMILY_PLAIN,
                    edit(
                        source,
                        &[
                            (decl_span.0, decl_span.1, vec![]),
                            (span_start, span_end, cs(&before_text)),
                        ],
                    ),
                );
            }

            // Cap handled inside push
        }

        pos += 1;
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "read_before_overwrite_temp_inline.variants" => {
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
    fn rewrites_read_before_overwrite_temp_and_reuses_guard_call() {
        let src = cs(
            "\
s32 osContStartReadData();
extern char gSiMesgQueue[];
s32 func_80231848(void *arg0, s32 arg1)
{
  s32 sp34;
  s32 temp_t8;
  if (osContStartReadData(gSiMesgQueue) & (~4))
  {
    temp_t8 = (*((s32 *) (((char *) arg0) + 0x10))) & 0xFFFFFFFFFFFFFFFFu;
    *((s32 *) (((char *) arg0) + 0x10)) = 0;
    *((f32 *) (((char *) arg0) + 4)) = 0.0f;
    *((f32 *) (((char *) arg0) + 8)) = 0.0f;
    *((s32 *) (((char *) arg0) + 0x14)) = temp_t8;
    return 0;
  }
  return 1;
}
",
        );
        let res = variants(&src, &cs("func_80231848"));
        assert!(res.len() >= 2, "expected reuse + plain variants, got {}", res.len());

        let reuse = res
            .iter()
            .find(|(f, _)| to_string(f) == FAMILY_REUSE)
            .map(|(_, t)| to_string(t))
            .expect("expected reuse guard call variant");
        assert!(
            reuse.contains("s32 temp_t8;")
                && reuse.contains("temp_t8 = osContStartReadData(gSiMesgQueue);\n  if (temp_t8 & (~4))")
                && reuse.contains(
                    "*((f32 *) (((char *) arg0) + 4)) = 0.0f;\n    \
*((f32 *) (((char *) arg0) + 8)) = 0.0f;\n    \
*((s32 *) (((char *) arg0) + 0x14)) = *((s32 *) (((char *) arg0) + 0x10));\n    \
*((s32 *) (((char *) arg0) + 0x10)) = 0;"
                )
                && !reuse.contains("0xFFFFFFFFFFFFFFFFu"),
            "unexpected reuse output:\n{reuse}"
        );

        let plain = res
            .iter()
            .find(|(f, _)| to_string(f) == FAMILY_PLAIN)
            .map(|(_, t)| to_string(t))
            .expect("expected plain variant");
        assert!(
            !plain.contains("temp_t8")
                && plain.contains(
                    "*((s32 *) (((char *) arg0) + 0x14)) = *((s32 *) (((char *) arg0) + 0x10));\n    \
*((s32 *) (((char *) arg0) + 0x10)) = 0;"
                ),
            "unexpected plain output:\n{plain}"
        );
    }

    #[test]
    fn rewrites_plain_block_without_enclosing_call_guard() {
        let src = cs(
            "\
void reset_state(State *s)
{
  s32 old;
  old = s->cur;
  s->cur = 0;
  s->x = 0.0f;
  s->prev = old;
}
",
        );
        let res = variants(&src, &cs("reset_state"));
        assert_eq!(res.len(), 2);
        let first = to_string(&res[0].1);
        assert!(
            !first.contains("old")
                && first.contains("s->x = 0.0f;\n  s->prev = s->cur;\n  s->cur = 0;"),
            "unexpected output:\n{first}"
        );
    }

    #[test]
    fn skips_when_temp_is_used_elsewhere() {
        let src = cs(
            "\
s32 reset_state(State *s)
{
  s32 old;
  old = s->cur;
  s->cur = 0;
  s->prev = old;
  return old;
}
",
        );
        let res = variants(&src, &cs("reset_state"));
        assert!(res.is_empty());
    }
}
