//! Rust-only repair: stage a truncated float expression `(s32)(expr)` out of an
//! integer addition `base + (s32)(expr)` (or `(s32)(expr) + base`) into an `s32`
//! local immediately before the statement (or contiguous run of statements
//! sharing the same `base + (s32)(expr)`).
//!
//! ```text
//! geomVtxRecAppend(x0, arg2 + (s32)(1 * inv), ...);
//! geomVtxRecAppend(x1, arg2 + (s32)(1 * inv), ...);
//!   ->
//! y = (s32)(1 * inv);
//! geomVtxRecAppend(x0, arg2 + y, ...);
//! geomVtxRecAppend(x1, arg2 + y, ...);
//! ```
//!
//! Hypothesis (observed on N64 IDO 5.3 `-O2 -mips2`, `func_802BA8A4` in
//! `aero-fighters-assaul` without compiler source):
//! - When `arg2 + (s32)(float_expr)` is written inline as a call argument, IDO
//!   5.3 emits `addu $a1, $t2, $t3` (placing the `mfc1` result first instead of
//!   `arg2`), which rotates its round-robin temporary register allocator
//!   (`$t0..$t9`) for the remainder of the function (29 regalloc rows, score 145).
//! - Rewriting to `y = arg2; y += (s32)(float_expr);` fixes `addu` operand order
//!   (145 -> 6), but because `y` becomes live across the call before the first
//!   argument (`arg1 - 0x22`), uopt swaps their spill slots (`0x54($sp)` /
//!   `0x50($sp)`).
//! - Staging only the truncation `y = (s32)(float_expr);` and passing `arg2 + y`
//!   lets `y` die before the call (preserving spill slot order) while keeping
//!   `arg2` as the first operand of `addu` (145 -> 0, byte-identical).
//! - Reusing an existing non-overlapping `s32` local avoids reserving an extra
//!   4-byte IDO local stack home; a fresh `s32 __stage_trunc;` variant is also
//!   offered when no suitable local exists.

use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_float_trunc_add_stage";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 118,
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

fn matching_paren(s: &str, open_idx: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    if bytes.get(open_idx) != Some(&b'(') {
        return None;
    }
    let mut depth = 0usize;
    for (i, &b) in bytes[open_idx..].iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open_idx + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn contains_ident(text: &str, ident: &str) -> bool {
    let bytes = text.as_bytes();
    let ib = ident.as_bytes();
    let mut i = 0usize;
    while i + ib.len() <= bytes.len() {
        if bytes[i..].starts_with(ib) {
            let before_ok = i == 0 || !is_ident_char(bytes[i - 1]);
            let after_ok = bytes
                .get(i + ib.len())
                .is_none_or(|&b| !is_ident_char(b));
            if before_ok && after_ok {
                return true;
            }
            i += ib.len();
            continue;
        }
        i += 1;
    }
    false
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TruncAddMatch {
    /// Byte span in the line covering `base + (s32)(inner)` or `(s32)(inner) + base`.
    start: usize,
    end: usize,
    base: String,
    cast_type: String,
    inner: String,
}

/// Find the first `base + (s32)(inner)` or `(s32)(inner) + base` on `line` where
/// `base` is an identifier and `inner` is a compound expression (contains an
/// operator or call).
fn find_trunc_add_on_line(line: &str) -> Option<TruncAddMatch> {
    let bytes = line.as_bytes();
    let cast_prefixes = ["(s32)", "(int)"];
    let mut pos = 0usize;
    while pos < bytes.len() {
        let mut best: Option<(usize, &str)> = None;
        for &pat in &cast_prefixes {
            if let Some(rel) = line[pos..].find(pat) {
                let idx = pos + rel;
                if best.is_none_or(|(b, _)| idx < b) {
                    best = Some((idx, pat));
                }
            }
        }
        let Some((cast_idx, pat)) = best else {
            break;
        };
        pos = cast_idx + pat.len();
        // After `(s32)`, skip whitespace and expect `(`.
        let mut p = cast_idx + pat.len();
        while p < bytes.len() && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if bytes.get(p) != Some(&b'(') {
            continue;
        }
        let Some(close) = matching_paren(line, p) else {
            continue;
        };
        let inner = line[p + 1..close].trim();
        if inner.is_empty()
            || is_ident(inner)
            || (!inner.contains('*')
                && !inner.contains('/')
                && !inner.contains('+')
                && !inner.contains('-')
                && !inner.contains('('))
        {
            continue;
        }
        let cast_end = close + 1;

        // Form 1: `base + (s32)(inner)`
        let before = &line[..cast_idx];
        let trimmed_before = before.trim_end();
        if let Some(before_plus) = trimmed_before.strip_suffix('+') {
            // Avoid `++` or `+=`
            if !before_plus.ends_with('+') {
                let lhs_trim = before_plus.trim_end();
                let ident_start = lhs_trim
                    .rfind(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .map_or(0, |i| i + 1);
                let base = &lhs_trim[ident_start..];
                // Make sure base isn't preceded by `.` or `->`
                let prefix_before_base = lhs_trim[..ident_start].trim_end();
                let member_access =
                    prefix_before_base.ends_with('.') || prefix_before_base.ends_with("->");
                if is_ident(base) && !member_access {
                    return Some(TruncAddMatch {
                        start: ident_start,
                        end: cast_end,
                        base: base.to_string(),
                        cast_type: pat.to_string(),
                        inner: inner.to_string(),
                    });
                }
            }
        }

        // Form 2: `(s32)(inner) + base`
        let after = &line[cast_end..];
        let after_ws = after.len() - after.trim_start().len();
        let trimmed_after = &after[after_ws..];
        if let Some(after_plus) = trimmed_after.strip_prefix('+') {
            if !after_plus.starts_with('+') && !after_plus.starts_with('=') {
                let rhs_ws = after_plus.len() - after_plus.trim_start().len();
                let rhs_rest = &after_plus[rhs_ws..];
                let ident_len = rhs_rest
                    .find(|c: char| !c.is_ascii_alphanumeric() && c != '_')
                    .unwrap_or(rhs_rest.len());
                let base = &rhs_rest[..ident_len];
                // Ensure `base` is not followed by `(`, `[`, `.`, `->`, `*`, `/`
                let tail = rhs_rest[ident_len..].trim_start();
                let bad_tail = tail.starts_with('(')
                    || tail.starts_with('[')
                    || tail.starts_with('.')
                    || tail.starts_with("->")
                    || tail.starts_with('*')
                    || tail.starts_with('/');
                if is_ident(base) && !bad_tail {
                    let end = cast_end + after_ws + 1 + rhs_ws + ident_len;
                    return Some(TruncAddMatch {
                        start: cast_idx,
                        end,
                        base: base.to_string(),
                        cast_type: pat.to_string(),
                        inner: inner.to_string(),
                    });
                }
            }
        }
    }
    None
}

#[derive(Clone, Debug)]
struct Run {
    line_indices: Vec<usize>,
    base: String,
    cast_type: String,
    inner: String,
    indent: String,
}

fn find_runs(stmt_lines: &[String]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    let mut i = 0usize;
    while i < stmt_lines.len() {
        let line = &stmt_lines[i];
        let trimmed = line.trim();
        // Skip control-flow headers / labels / declarations; target plain call/assignment statements.
        if trimmed.is_empty()
            || trimmed.starts_with("if ")
            || trimmed.starts_with("if(")
            || trimmed.starts_with("while")
            || trimmed.starts_with("for")
            || trimmed.starts_with("switch")
            || trimmed.starts_with("return")
            || !trimmed.ends_with(';')
        {
            i += 1;
            continue;
        }
        let Some(m) = find_trunc_add_on_line(line) else {
            i += 1;
            continue;
        };
        let indent: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let mut indices = vec![i];
        let mut j = i + 1;
        while j < stmt_lines.len() {
            let next_line = &stmt_lines[j];
            let next_indent: String = next_line
                .chars()
                .take_while(|c| *c == ' ' || *c == '\t')
                .collect();
            if next_indent != indent {
                break;
            }
            if let Some(m2) = find_trunc_add_on_line(next_line) {
                if m2.base == m.base && m2.cast_type == m.cast_type && m2.inner == m.inner {
                    indices.push(j);
                    j += 1;
                    continue;
                }
            }
            break;
        }
        runs.push(Run {
            line_indices: indices,
            base: m.base,
            cast_type: m.cast_type,
            inner: m.inner,
            indent,
        });
        i = j;
    }
    runs
}

/// Find existing `s32` / `int` scalar local variable names in `decl_lines` that
/// do not appear in any of the targeted `runs`.
fn reusable_s32_locals(decl_lines: &[String], stmt_lines: &[String], runs: &[Run]) -> Vec<String> {
    let mut out = Vec::new();
    for line in decl_lines {
        let t = line.trim();
        if !t.ends_with(';')
            || t.contains('[')
            || t.contains(',')
            || t.contains('=')
            || t.contains('*')
            || t.contains('(')
        {
            continue;
        }
        let body = t[..t.len() - 1].trim();
        let rest = body
            .strip_prefix("s32 ")
            .or_else(|| body.strip_prefix("int "));
        let Some(name) = rest.map(str::trim) else {
            continue;
        };
        if !is_ident(name) {
            continue;
        }
        let used_in_run = runs.iter().any(|r| {
            r.base == name
                || contains_ident(&r.inner, name)
                || r.line_indices
                    .iter()
                    .any(|&idx| contains_ident(&stmt_lines[idx], name))
        });
        if !used_in_run {
            out.push(name.to_string());
        }
    }
    out
}

fn apply_runs(stmt_lines: &[String], runs: &[&Run], tmp: &str) -> String {
    let mut out = String::new();
    let mut run_by_start: Vec<(usize, &Run)> =
        runs.iter().map(|r| (r.line_indices[0], *r)).collect();
    run_by_start.sort_by_key(|(idx, _)| *idx);

    let mut run_lines: HashSet<usize> = HashSet::new();
    for r in runs {
        for &idx in &r.line_indices {
            run_lines.insert(idx);
        }
    }

    for (idx, line) in stmt_lines.iter().enumerate() {
        if let Some((_, run)) = run_by_start.iter().find(|(s, _)| *s == idx) {
            out.push_str(&format!(
                "{}{tmp} = {}({});\n",
                run.indent, run.cast_type, run.inner
            ));
        }
        if run_lines.contains(&idx) {
            let mut cur = line.clone();
            while let Some(m) = find_trunc_add_on_line(&cur) {
                let rep = format!("{} + {tmp}", m.base);
                let mut next = String::with_capacity(cur.len());
                next.push_str(&cur[..m.start]);
                next.push_str(&rep);
                next.push_str(&cur[m.end..]);
                cur = next;
            }
            out.push_str(&cur);
        } else {
            out.push_str(line);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[s..e].iter().collect();
    let (lines, a, b) = if let Some(found) = declaration_block(&body) {
        found
    } else {
        let lines: Vec<String> = body.split_inclusive('\n').map(str::to_string).collect();
        let Some(open_idx) = lines.iter().position(|l| l.contains('{')) else {
            return vec![];
        };
        (lines, open_idx + 1, open_idx + 1)
    };
    let decl_lines = &lines[a..b];
    let stmt_lines = &lines[b..];
    let runs = find_runs(stmt_lines);
    if runs.is_empty() {
        return vec![];
    }

    let prefix: String = lines[..a].concat();
    let decl_text: String = decl_lines.concat();
    let decl_indent: String = decl_lines
        .first()
        .or_else(|| stmt_lines.first())
        .map(|l| l.chars().take_while(|c| *c == ' ' || *c == '\t').collect())
        .unwrap_or_else(|| "    ".to_string());

    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let mut push_cand = |new_body: String| {
        if new_body != body && seen.insert(new_body.clone()) && out.len() < LIMIT {
            let mut t: Vec<char> = source[..s].to_vec();
            t.extend(new_body.chars());
            t.extend_from_slice(&source[e..]);
            out.push((cs(FAMILY), t));
        }
    };

    let all_runs: Vec<&Run> = runs.iter().collect();

    // 1. Reuse existing non-overlapping `s32` locals first (preserves IDO stack frame size).
    let reusable = reusable_s32_locals(decl_lines, stmt_lines, &runs);
    for local in reusable.iter().take(2) {
        let new_stmts = apply_runs(stmt_lines, &all_runs, local);
        push_cand(format!("{prefix}{decl_text}{new_stmts}"));
    }

    // 2. Fresh `s32 __stage_trunc;` local (for functions without a reusable `s32` local).
    if !body.contains("__stage_trunc") {
        let fresh_decl = format!("{decl_text}{decl_indent}s32 __stage_trunc;\n");
        let new_stmts = apply_runs(stmt_lines, &all_runs, "__stage_trunc");
        push_cand(format!("{prefix}{fresh_decl}{new_stmts}"));
    }

    // 3. Individual runs when there are multiple runs.
    if runs.len() > 1 {
        let tmp_name = reusable
            .first()
            .map(String::as_str)
            .unwrap_or("__stage_trunc");
        let dtext = if reusable.is_empty() && !body.contains("__stage_trunc") {
            format!("{decl_text}{decl_indent}s32 __stage_trunc;\n")
        } else {
            decl_text.clone()
        };
        for run in &runs {
            let new_stmts = apply_runs(stmt_lines, &[run], tmp_name);
            push_cand(format!("{prefix}{dtext}{new_stmts}"));
        }
    }

    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_float_trunc_add_stage.variants" => {
            let out = variants(&text(args[0]), &text(args[1]));
            Some(list(&out, |(family, source)| {
                tuple(&[s(family), s(source)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stages_trunc_add_reusing_s32_local_and_fresh_local() {
        let src = "\
void draw(s32, s32, s32);

void func_802BA8A4(s32 arg1, s32 arg2, f32 inv) {
    s32 y;

    y = arg2;
    draw(arg1 - 0x22, arg2 + (s32)(1 * inv), 0);
    draw(arg1 - 9, arg2 + (s32)(1 * inv), 0);
    draw(arg1 - 9, arg2 + (s32)(7.0f * inv), 1);
    draw(arg1 - 0x22, arg2 + (s32)(7.0f * inv), 1);
}
";
        let res = variants(&cs(src), &cs("func_802BA8A4"));
        assert!(!res.is_empty());
        assert!(res.iter().all(|(f, _)| f == &cs(FAMILY)));
        let cands: Vec<String> = res
            .iter()
            .map(|(_, c)| c.iter().collect::<String>())
            .collect();
        // Combined candidate reusing `y`
        assert!(
            cands.iter().any(|c| {
                c.contains("    y = (s32)(1 * inv);\n    draw(arg1 - 0x22, arg2 + y, 0);\n    draw(arg1 - 9, arg2 + y, 0);")
                    && c.contains("    y = (s32)(7.0f * inv);\n    draw(arg1 - 9, arg2 + y, 1);\n    draw(arg1 - 0x22, arg2 + y, 1);")
                    && !c.contains("__stage_trunc")
            }),
            "expected reusable-local candidate in {cands:#?}"
        );
        // Combined candidate with fresh `__stage_trunc`
        assert!(
            cands.iter().any(|c| {
                c.contains("s32 __stage_trunc;")
                    && c.contains("__stage_trunc = (s32)(1 * inv);")
                    && c.contains("arg2 + __stage_trunc")
            }),
            "expected fresh-local candidate in {cands:#?}"
        );
    }

    #[test]
    fn handles_reversed_operand_order() {
        let src = "\
void draw(s32, s32);

void f(s32 x, s32 y, f32 inv) {
    draw(x, (s32)(7.0f * inv) + y);
}
";
        let res = variants(&cs(src), &cs("f"));
        assert!(!res.is_empty());
        let first: String = res[0].1.iter().collect();
        assert!(first.contains("__stage_trunc = (s32)(7.0f * inv);"));
        assert!(first.contains("draw(x, y + __stage_trunc);"));
    }

    #[test]
    fn ignores_plain_casts_and_non_add() {
        let src = "\
void draw(s32, s32);

void f(s32 x, s32 y, f32 inv) {
    draw(x, y - (s32)(7.0f * inv));
    draw(x, y + (s32)(inv));
}
";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
