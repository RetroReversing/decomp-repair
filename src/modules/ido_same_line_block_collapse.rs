//! Rust-only repair: collapse multi-line `if`/`else` chains (optionally with an immediately preceding
//! setup assignment) or the executable body onto a single source line, mimicking a C `#define` macro
//! expansion.
//!
//! ```text
//! t = (*(s32 *)(arg0 + 0x20)) & 0xFF;        t = (*(s32 *)(arg0 + 0x20)) & 0xFF; if (t == 0) { sel = A; } else if (t == 1) { sel = B; } else { sel = A; }
//! if (t == 0)
//! {
//!   sel = A;
//! }
//! else if (t == 1)                     ->
//! {
//!   sel = B;
//! }
//! else
//! {
//!   sel = A;
//! }
//! ```
//!
//! Why (N64 IDO 7.1 `-O2 -mips2 -G 0`, a 143-instruction input-dispatch function `func_802DD944`
//! in an N64 flight-combat game, score 120 -> 0):
//! Hypothesis (unconfirmed in IDO source, which is proprietary): under IDO 7.1 `-O2`, source line
//! numbers participate in instruction-scheduling tie-breaking (`uopt`/`as1`). When a repeated
//! selector pattern (`t = ...; if (t == 0) ... else if (t == 1) ... else ...`) is expanded from a
//! C macro onto a single source line, IDO emits `addiu $at, $zero, 1` before `lui $a1, %hi(sym)`;
//! when the same statements are formatted across multiple lines, IDO emits `lui $a1, %hi(sym)`
//! before `addiu $at, $zero, 1`. `same_line_store_reverse` skips control-flow keywords and braces,
//! so it cannot collapse `if`/`else` chains.
use std::collections::HashSet;

use super::csource::find;
use super::declaration_front::declaration_block;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "ido_same_line_block_collapse";
const LIMIT: usize = 24;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 181,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

#[derive(Clone, Debug)]
struct IfChain {
    start: usize,
    end: usize, // inclusive
    with_prev: Option<usize>,
    has_else: bool,
}

fn starts_with_kw(s: &str, kw: &str) -> bool {
    if !s.starts_with(kw) {
        return false;
    }
    let rest = &s[kw.len()..];
    match rest.as_bytes().first() {
        None => true,
        Some(&b) => !(b.is_ascii_alphanumeric() || b == b'_'),
    }
}

fn line_has_unsafe_syntax(line: &str) -> bool {
    let t = line.trim_start();
    if t.starts_with('#') {
        return true;
    }
    // Avoid collapsing `//` comments (which would comment out everything joined after them).
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut in_chr = false;
    let mut esc = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if esc {
            esc = false;
            i += 1;
            continue;
        }
        if in_str {
            if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_chr {
            if b == b'\\' {
                esc = true;
            } else if b == b'\'' {
                in_chr = false;
            }
            i += 1;
            continue;
        }
        if b == b'"' {
            in_str = true;
        } else if b == b'\'' {
            in_chr = true;
        } else if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            return true;
        }
        i += 1;
    }
    false
}

/// Update brace/paren depth and block-comment state across a single line.
/// Returns `(saw_brace, ended_with_semi_at_depth0)`.
fn scan_line_delims(
    line: &str,
    brace_depth: &mut i32,
    paren_depth: &mut i32,
    in_block_comment: &mut bool,
) -> (bool, bool) {
    let bytes = line.as_bytes();
    let mut in_str = false;
    let mut in_chr = false;
    let mut esc = false;
    let mut saw_brace = false;
    let mut last_sig_semi = false;
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if *in_block_comment {
            if b == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                *in_block_comment = false;
                i += 2;
                continue;
            }
            i += 1;
            continue;
        }
        if esc {
            esc = false;
            i += 1;
            continue;
        }
        if in_str {
            if b == b'\\' {
                esc = true;
            } else if b == b'"' {
                in_str = false;
            }
            i += 1;
            continue;
        }
        if in_chr {
            if b == b'\\' {
                esc = true;
            } else if b == b'\'' {
                in_chr = false;
            }
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            *in_block_comment = true;
            i += 2;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            break;
        }
        match b {
            b'"' => {
                in_str = true;
                last_sig_semi = false;
            }
            b'\'' => {
                in_chr = true;
                last_sig_semi = false;
            }
            b'(' => {
                *paren_depth += 1;
                last_sig_semi = false;
            }
            b')' => {
                *paren_depth -= 1;
                last_sig_semi = false;
            }
            b'{' => {
                *brace_depth += 1;
                saw_brace = true;
                last_sig_semi = false;
            }
            b'}' => {
                *brace_depth -= 1;
                saw_brace = true;
                last_sig_semi = false;
            }
            b';' if *brace_depth == 0 && *paren_depth == 0 => {
                last_sig_semi = true;
            }
            b' ' | b'\t' | b'\r' | b'\n' => {}
            _ => {
                last_sig_semi = false;
            }
        }
        i += 1;
    }
    (saw_brace, last_sig_semi)
}

fn is_simple_preceding_stmt(line: &str, target_indent: &str) -> bool {
    if line_has_unsafe_syntax(line) {
        return false;
    }
    let trimmed = line.trim();
    if !trimmed.ends_with(';') {
        return false;
    }
    let indent: &str = &line[..line.len() - line.trim_start().len()];
    if indent != target_indent {
        return false;
    }
    if trimmed.contains('{') || trimmed.contains('}') {
        return false;
    }
    for kw in [
        "return", "if", "else", "while", "for", "switch", "case", "default", "goto", "break",
        "continue", "do",
    ] {
        if starts_with_kw(trimmed, kw) {
            return false;
        }
    }
    true
}

fn next_non_empty(lines: &[&str], mut idx: usize, limit: usize) -> Option<usize> {
    while idx < limit {
        if !lines[idx].trim().is_empty() {
            return Some(idx);
        }
        idx += 1;
    }
    None
}

fn prev_non_empty(lines: &[&str], idx: usize, floor: usize) -> Option<usize> {
    let mut i = idx;
    while i > floor {
        i -= 1;
        if !lines[i].trim().is_empty() {
            return Some(i);
        }
    }
    None
}

/// Find multi-line `if`/`else if`/`else` chains in `lines[exec_start..exec_end]`.
fn find_if_chains(lines: &[&str], exec_start: usize, exec_end: usize) -> Vec<IfChain> {
    let mut chains = Vec::new();
    let mut i = exec_start;
    while i < exec_end {
        let trimmed = lines[i].trim_start();
        if !starts_with_kw(trimmed, "if") {
            i += 1;
            continue;
        }
        // Skip `else if` whose `else` was on the immediately preceding non-empty line.
        if let Some(p) = prev_non_empty(lines, i, exec_start) {
            let pt = lines[p].trim();
            if pt == "else" {
                i += 1;
                continue;
            }
        }
        let mut brace_depth = 0i32;
        let mut paren_depth = 0i32;
        let mut in_comment = false;
        let mut cur = i;
        let mut has_else = false;
        let mut end = i;
        let mut valid = true;

        'chain: loop {
            let mut branch_saw_brace = false;
            loop {
                if cur >= exec_end {
                    valid = false;
                    break 'chain;
                }
                if line_has_unsafe_syntax(lines[cur]) {
                    valid = false;
                    break 'chain;
                }
                let (sb, semi0) =
                    scan_line_delims(lines[cur], &mut brace_depth, &mut paren_depth, &mut in_comment);
                if sb {
                    branch_saw_brace = true;
                }
                if brace_depth < 0 || paren_depth < 0 {
                    valid = false;
                    break 'chain;
                }
                end = cur;
                cur += 1;
                if !in_comment && brace_depth == 0 && paren_depth == 0 {
                    if branch_saw_brace || semi0 {
                        break;
                    }
                    // Still on `if (...)` header waiting for `{` or body line on next line.
                }
            }
            // Check if the next non-empty line continues with `else`.
            if let Some(nxt) = next_non_empty(lines, cur, exec_end) {
                let nt = lines[nxt].trim_start();
                if starts_with_kw(nt, "else") {
                    has_else = true;
                    cur = nxt;
                    continue 'chain;
                }
            }
            break 'chain;
        }

        if valid && end > i {
            let indent = &lines[i][..lines[i].len() - lines[i].trim_start().len()];
            let with_prev = prev_non_empty(lines, i, exec_start)
                .filter(|&p| is_simple_preceding_stmt(lines[p], indent));
            chains.push(IfChain {
                start: i,
                end,
                with_prev,
                has_else,
            });
        }
        i += 1;
    }
    chains
}

/// Collapse each `(start..=end)` span (sorted, non-overlapping) onto a single line.
fn collapse_spans(lines: &[&str], spans: &[(usize, usize)]) -> Option<String> {
    if spans.is_empty() {
        return None;
    }
    for &(a, b) in spans {
        if a >= b || b >= lines.len() {
            return None;
        }
        if (a..=b).any(|idx| line_has_unsafe_syntax(lines[idx])) {
            return None;
        }
    }
    let mut out: Vec<String> = Vec::with_capacity(lines.len());
    let mut i = 0;
    let mut s_idx = 0;
    while i < lines.len() {
        if s_idx < spans.len() && i == spans[s_idx].0 {
            let (a, b) = spans[s_idx];
            let indent = &lines[a][..lines[a].len() - lines[a].trim_start().len()];
            let parts: Vec<&str> = (a..=b)
                .map(|k| lines[k].trim())
                .filter(|t| !t.is_empty())
                .collect();
            out.push(format!("{}{}", indent, parts.join(" ")));
            i = b + 1;
            s_idx += 1;
        } else {
            out.push(lines[i].to_string());
            i += 1;
        }
    }
    Some(out.join("\n"))
}

/// Filter to non-overlapping spans, preferring innermost or sequential spans.
fn select_non_overlapping(spans: Vec<(usize, usize)>) -> Vec<(usize, usize)> {
    let mut kept: Vec<(usize, usize)> = Vec::new();
    for (a, b) in spans {
        if let Some(&(_, last_b)) = kept.last() {
            if a <= last_b {
                continue;
            }
        }
        kept.push((a, b));
    }
    kept
}

/// Find `(exec_start, exec_end)` line indices in `lines` (executable statements inside the
/// function body, after declarations and before the closing `}`).
fn executable_line_range(body: &str, lines: &[&str]) -> Option<(usize, usize)> {
    if lines.len() < 3 {
        return None;
    }
    // Find closing `}` line of the function.
    let close_line = lines.iter().rposition(|l| l.trim() == "}")?;
    // Find the end of the declaration block via `declaration_block` if available, else first `{`.
    let exec_byte_offset = if let Some((_, _, decl_end)) = declaration_block(body) {
        decl_end
    } else {
        body.find('{').map(|p| p + 1)?
    };
    let mut byte_pos = 0usize;
    let mut exec_start = 0usize;
    for (idx, line) in lines.iter().enumerate() {
        let next_pos = byte_pos + line.len() + 1;
        if byte_pos >= exec_byte_offset {
            exec_start = idx;
            break;
        }
        byte_pos = next_pos;
    }
    while exec_start < close_line && lines[exec_start].trim().is_empty() {
        exec_start += 1;
    }
    if exec_start >= close_line {
        return None;
    }
    Some((exec_start, close_line))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else {
        return vec![];
    };
    let body: String = source[start..end].iter().collect();
    let prefix: String = source[..start].iter().collect();
    let suffix: String = source[end..].iter().collect();
    let lines: Vec<&str> = body.split('\n').collect();

    let Some((exec_start, exec_end)) = executable_line_range(&body, &lines) else {
        return vec![];
    };

    let chains = find_if_chains(&lines, exec_start, exec_end);
    let mut bodies: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    seen.insert(body.clone());

    let mut push = |cand: Option<String>| {
        if bodies.len() >= LIMIT {
            return;
        }
        if let Some(c) = cand {
            if seen.insert(c.clone()) {
                bodies.push(c);
            }
        }
    };

    // 1. Combined collapse of all non-overlapping multi-line `if`/`else` chains (`has_else`).
    //    Emit with preceding setup statement first, then without the first chain (in case an
    //    initial block keeps its multi-line schedule), then without preceding statements.
    let else_chains: Vec<&IfChain> = chains.iter().filter(|c| c.has_else).collect();
    // Filter out outer chains that strictly enclose another `else_chain` so we collapse the
    // leaf `if`/`else` selector blocks rather than swallowing the entire function.
    let leaf_else: Vec<&IfChain> = else_chains
        .iter()
        .copied()
        .filter(|c| {
            !else_chains
                .iter()
                .any(|other| (other.start > c.start && other.end <= c.end) || (other.start >= c.start && other.end < c.end))
        })
        .collect();

    if leaf_else.len() >= 2 {
        let all_with_prev = select_non_overlapping(
            leaf_else
                .iter()
                .map(|c| (c.with_prev.unwrap_or(c.start), c.end))
                .collect(),
        );
        push(collapse_spans(&lines, &all_with_prev));

        let skip_first_with_prev = select_non_overlapping(
            leaf_else[1..]
                .iter()
                .map(|c| (c.with_prev.unwrap_or(c.start), c.end))
                .collect(),
        );
        push(collapse_spans(&lines, &skip_first_with_prev));

        let all_plain = select_non_overlapping(
            leaf_else.iter().map(|c| (c.start, c.end)).collect(),
        );
        push(collapse_spans(&lines, &all_plain));

        let skip_first_plain = select_non_overlapping(
            leaf_else[1..].iter().map(|c| (c.start, c.end)).collect(),
        );
        push(collapse_spans(&lines, &skip_first_plain));
    }

    // 2. Whole executable body collapsed onto one line (and interior of single outer `if`).
    if exec_end > exec_start + 1 {
        push(collapse_spans(&lines, &[(exec_start, exec_end - 1)]));
    }
    if let Some(outer) = chains.first() {
        if outer.start == exec_start && outer.end + 1 == exec_end && !outer.has_else {
            // Find opening `{` of outer `if` and collapse its interior.
            if let Some(open_idx) = (outer.start..outer.end).find(|&k| lines[k].contains('{')) {
                if open_idx + 2 < outer.end {
                    push(collapse_spans(&lines, &[(open_idx + 1, outer.end - 1)]));
                }
            }
        }
    }

    // 3. Individual multi-line `if`/`else` chains (leaf `has_else` first, then others).
    for c in &leaf_else {
        if let Some(p) = c.with_prev {
            push(collapse_spans(&lines, &[(p, c.end)]));
        }
        push(collapse_spans(&lines, &[(c.start, c.end)]));
    }
    for c in &chains {
        if !c.has_else {
            if let Some(p) = c.with_prev {
                push(collapse_spans(&lines, &[(p, c.end)]));
            }
            push(collapse_spans(&lines, &[(c.start, c.end)]));
        }
    }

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
        "ido_same_line_block_collapse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, func: &str) -> Vec<String> {
        variants(&cs(src), &cs(func))
            .into_iter()
            .map(|(_, c)| c.into_iter().collect())
            .collect()
    }

    #[test]
    fn collapses_repeated_selector_if_else_chains_with_setup_stmt() {
        let src = "\
extern s32 A0;
extern s32 A1;
extern s32 B0;
extern s32 B1;
void f(u8 *arg0)
{
  u8 t;
  s32 sel;
  if (arg0 != 0)
  {
    t = (*(s32 *)(arg0 + 0x20)) & 0xFF;
    if (t == 0)
    {
      sel = A0;
    }
    else
      if (t == 1)
    {
      sel = A1;
    }
    else
    {
      sel = A0;
    }
    t = (*(s32 *)(arg0 + 0x20)) & 0xFF;
    if (t == 0)
    {
      sel = B0;
    }
    else
      if (t == 1)
    {
      sel = B1;
    }
    else
    {
      sel = B0;
    }
  }
}
";
        let out = kids(src, "f");
        assert!(
            out.iter().any(|c| c.contains(
                "    t = (*(s32 *)(arg0 + 0x20)) & 0xFF; if (t == 0) { sel = A0; } else if (t == 1) { sel = A1; } else { sel = A0; }\n"
            ) && c.contains(
                "    t = (*(s32 *)(arg0 + 0x20)) & 0xFF; if (t == 0) { sel = B0; } else if (t == 1) { sel = B1; } else { sel = B0; }\n"
            )),
            "expected combined collapse of both selector chains; got:\n{}",
            out.join("\n---\n")
        );
    }

    #[test]
    fn skips_spans_with_line_comments_or_preprocessor() {
        let src = "\
void f(s32 x, s32 *out)
{
  if (x == 0)
  {
    // keep comment safe
    *out = 1;
  }
  else
  {
    *out = 2;
  }
}
";
        assert!(kids(src, "f").is_empty());
    }
}
