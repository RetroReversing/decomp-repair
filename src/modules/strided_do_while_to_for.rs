//! Rust-only repair: rewrite a strided `do { ... } while (counter != N * S);` loop with lockstep
//! pointer increments back into the counted `for (counter = 0; counter < N; counter++)` loop it
//! came from.
//!
//! Under IDO 7.1 `-O2` (and GCC), a counted `for (i = 0; i < N; i++)` over an array of stride `S`
//! is strength-reduced into a byte-offset counter `c = 0; ... c += S; while (c != N * S)` and
//! lockstep pointer induction variables (`p = base; ... p += S;`, plus derived pointers such as
//! `q = p + OFF` hoisted before the loop and stepped by `S` in the branch delay slot).
//!
//! m2c decompiles that strength-reduced loop as:
//!
//! ```c
//! p = base;
//! c = 0;
//! do {
//!     q = p + OFF;
//!     ...
//!     c += S;
//!     p += S;
//!     q += S;
//! } while (c != N * S);
//! ```
//!
//! Keeping the `do-while` form leaves `q = p + OFF` inside the loop body (and hoisting
//! `q = base + OFF` before the loop by hand lets IDO CSE it with earlier `base + OFF` uses in the
//! function, inflating the stack frame). Rewriting the loop to `for (c = 0; c < N; c++)` with
//! `p = base + c * S;` at the top of the body lets the compiler's own loop strength reduction
//! recreate all three induction variables in the target's order and frame.
//!
//! Case: a 466-instruction N64 function (IDO 7.1 `-O2 -mips2 -G 0`): saved best 175 -> 0 in one
//! step.

use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "strided_do_while_to_for",
    families: &["strided_do_while_to_for"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "strided_do_while_to_for";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?";
const LIMIT: usize = 6;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn parse_u64(raw: &str) -> Option<u64> {
    let s = raw.trim().trim_end_matches(['u', 'U']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

fn regex_escape(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars() {
        if !(c.is_alphanumeric() || c == '_') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

fn matching_brace(clean: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, &c) in clean.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(k);
            }
        }
    }
    None
}

fn words(t: &[char], name: &str) -> Vec<(usize, usize)> {
    let p = format!(r"(?<![\w.>]){}(?!\w)", regex_escape(name));
    finditer(&re(&p), t, 0, t.len())
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

fn line_indent(source: &[char], pos: usize) -> String {
    let line_start = source[..pos]
        .iter()
        .rposition(|&c| c == '\n')
        .map_or(0, |i| i + 1);
    let mut end = line_start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    st(&source[line_start..end])
}

/// Top-level semicolon-terminated statements in `slice` (depth 0 in `{}` and `()`).
/// Returns `(start, end_inclusive_of_semi)` relative to `slice`.
fn top_level_stmts(clean: &[char]) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut brace = 0i32;
    let mut paren = 0i32;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < clean.len() {
        match clean[i] {
            '{' => brace += 1,
            '}' => {
                brace -= 1;
                if brace == 0 && paren == 0 {
                    start = i + 1;
                }
            }
            '(' => paren += 1,
            ')' => paren -= 1,
            ';' if brace == 0 && paren == 0 => {
                out.push((start, i + 1));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Parse a simple assignment `VAR = RHS;` (not `==`). Returns `(var, rhs)`.
fn parse_assign(stmt: &str) -> Option<(String, String)> {
    let t = stmt.trim().strip_suffix(';')?.trim();
    let eq = t.find('=')?;
    if t.as_bytes().get(eq + 1) == Some(&b'=') {
        return None;
    }
    let lhs = t[..eq].trim();
    if lhs.is_empty()
        || !lhs
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_')
        || lhs.chars().next()?.is_ascii_digit()
    {
        return None;
    }
    let rhs = t[eq + 1..].trim();
    if rhs.is_empty() {
        return None;
    }
    Some((lhs.to_string(), rhs.to_string()))
}

/// Parse `VAR += STRIDE;` or `VAR = VAR + STRIDE;`. Returns `(var, stride_raw, stride_val)`.
fn parse_step(stmt: &str) -> Option<(String, String, u64)> {
    let step_re = re(&format!(
        r"^\s*({ID})\s*(?:\+=\s*({NUM})|=\s*({ID})\s*\+\s*({NUM}))\s*;\s*$"
    ));
    let chars = cs(stmt);
    let m = step_re.match_at(&chars, 0)?;
    if m[1] != Some(chars.len()) {
        return None;
    }
    let g = |idx: usize| -> Option<String> {
        let a = m[2 * idx]?;
        let b = m[2 * idx + 1]?;
        Some(st(&chars[a..b]))
    };
    let var = g(1)?;
    let raw = if let Some(s1) = g(2) {
        s1
    } else {
        if g(3)? != var {
            return None;
        }
        g(4)?
    };
    let val = parse_u64(&raw)?;
    Some((var, raw, val))
}

/// Check if `var` is assigned anywhere in `clean` (simple `var =`, `var +=`, etc., not `==`).
fn is_assigned(clean: &[char], var: &str) -> bool {
    let p = format!(
        r"(?<![\w.>]){}(?!\w)\s*(?:=(?!=)|\+=|-=|\*=|/=|%=|&=|\|=|\^=|<<=|>>=|\+\+|--)",
        regex_escape(var)
    );
    re(&p).search(clean, 0).is_some()
}

/// Check if `var` is unconditionally assigned at top-level before its first use in `body_clean`.
fn assigned_at_top_level(body_clean: &[char], var: &str) -> bool {
    for (s, e) in top_level_stmts(body_clean) {
        let stmt = st(&body_clean[s..e]);
        if let Some((lhs, _)) = parse_assign(&stmt) {
            if lhs == var {
                return true;
            }
        }
    }
    false
}

/// Widen `(start, end)` to drop a single leading indent + trailing newline if it owns whole lines.
fn trim_span_start(source: &[char], mut start: usize) -> usize {
    while start > 0 && (source[start - 1] == ' ' || source[start - 1] == '\t') {
        start -= 1;
    }
    start
}

fn trim_span_end(source: &[char], mut end: usize) -> usize {
    while end < source.len() && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    if end < source.len() && source[end] == '\n' {
        end += 1;
    }
    end
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let mut out: Vec<(Text, Text)> = vec![];
    let Some(part) = view(source, name) else {
        return out;
    };
    let clean = &part.clean;
    let do_re = re(r"(?<![\w.])do\s*\{");
    let tail_re = re(&format!(
        r"\}}\s*while\s*\(\s*({ID})\s*(?:!=|<)\s*({NUM})\s*\)\s*;"
    ));
    let bad_re = re(r"(?<![\w.])(?:continue|goto)\b");

    let mut seen: Vec<Text> = vec![];

    for head in do_re.find_all(&clean[part.opening..part.end]) {
        if seen.len() >= LIMIT {
            break;
        }
        let do_start = part.opening + head[0].unwrap();
        let body_open = part.opening + head[1].unwrap() - 1;
        let Some(body_close) = matching_brace(clean, body_open) else {
            continue;
        };
        let Some(tail) = tail_re.match_at(clean, body_close) else {
            continue;
        };
        let tail_end = tail[1].unwrap();
        let g = |idx: usize| -> Option<String> {
            let a = tail[2 * idx]?;
            let b = tail[2 * idx + 1]?;
            Some(st(&clean[a..b]))
        };
        let (Some(counter), Some(limit_raw)) = (g(1), g(2)) else {
            continue;
        };
        let Some(limit_val) = parse_u64(&limit_raw) else {
            continue;
        };
        if limit_val < 2 {
            continue;
        }

        let body_clean = &clean[body_open + 1..body_close];
        if bad_re.search(body_clean, 0).is_some() {
            continue;
        }

        // Collect trailing `VAR += STRIDE;` statements at the end of the do-body.
        let stmts = top_level_stmts(body_clean);
        if stmts.is_empty() {
            continue;
        }
        let mut trailing_steps: Vec<(usize, usize, String, String, u64)> = vec![];
        for &(s, e) in stmts.iter().rev() {
            let stmt_str = st(&body_clean[s..e]);
            if let Some((var, raw, val)) = parse_step(&stmt_str) {
                trailing_steps.push((s, e, var, raw, val));
            } else {
                break;
            }
        }
        trailing_steps.reverse();

        // Find the counter's step among the trailing steps.
        let Some((_, _, _, stride_raw, stride_val)) = trailing_steps
            .iter()
            .find(|(_, _, v, _, _)| v == &counter)
            .cloned()
        else {
            continue;
        };
        if stride_val <= 1 || limit_val % stride_val != 0 {
            continue;
        }
        let count = limit_val / stride_val;
        if count < 2 {
            continue;
        }

        // Only consider trailing steps with the exact same stride.
        let first_step_rel = trailing_steps[0].0;
        if !trailing_steps.iter().all(|(_, _, _, _, v)| *v == stride_val) {
            continue;
        }

        // Body before the trailing steps: counter must not be referenced there.
        let body_prefix_clean = &body_clean[..first_step_rel];
        if !words(body_prefix_clean, &counter).is_empty() {
            continue;
        }

        // Counter must not be referenced after the loop.
        let after_loop_clean = &clean[tail_end..part.end];
        if !words(after_loop_clean, &counter).is_empty() {
            continue;
        }

        // Look at the immediately preceding top-level assignments before `do {`.
        let before_clean = &clean[part.opening + 1..do_start];
        let before_stmts = top_level_stmts(before_clean);
        let mut inits: Vec<(usize, usize, String, String)> = vec![];
        // Scan backwards from the last statement before `do {` for simple assignments.
        let mut prev_end = before_clean.len();
        for &(s, e) in before_stmts.iter().rev() {
            // Ensure only whitespace between this statement and the next.
            if !before_clean[e..prev_end].iter().all(|c| c.is_whitespace()) {
                break;
            }
            let stmt_str = st(&source[part.opening + 1 + s..part.opening + 1 + e]);
            if let Some((lhs, rhs)) = parse_assign(&stmt_str) {
                inits.push((part.opening + 1 + s, part.opening + 1 + e, lhs, rhs));
                prev_end = s;
                if inits.len() >= 4 {
                    break;
                }
            } else {
                break;
            }
        }
        inits.reverse();

        // Find `counter = 0;` in `inits`.
        let Some(counter_init_idx) = inits
            .iter()
            .position(|(_, _, lhs, rhs)| lhs == &counter && parse_u64(rhs) == Some(0))
        else {
            continue;
        };

        // Classify every other trailing step variable:
        // - lockstep pointer initialized before `do {` (and not otherwise assigned in body or read after loop)
        // - or dead derived pointer unconditionally assigned in body before its use (and not read after loop)
        let mut lockstep_ptrs: Vec<(usize, String, String)> = vec![];
        let mut valid = true;
        for (_, _, var, _, _) in &trailing_steps {
            if var == &counter {
                continue;
            }
            if !words(after_loop_clean, var).is_empty() {
                valid = false;
                break;
            }
            if let Some(idx) = inits.iter().position(|(_, _, lhs, _)| lhs == var) {
                let rhs = &inits[idx].3;
                let rhs_chars = cs(rhs);
                if !words(&rhs_chars, &counter).is_empty()
                    || !words(&rhs_chars, var).is_empty()
                    || is_assigned(body_prefix_clean, var)
                {
                    valid = false;
                    break;
                }
                lockstep_ptrs.push((idx, var.clone(), rhs.clone()));
            } else if assigned_at_top_level(body_prefix_clean, var) {
                // Dead trailing increment of a local reassigned each iteration.
            } else {
                valid = false;
                break;
            }
        }
        if !valid {
            continue;
        }

        // All consumed inits must form a contiguous suffix of `inits` right before `do {`.
        let mut consumed_indices: Vec<usize> = vec![counter_init_idx];
        for (idx, _, _) in &lockstep_ptrs {
            consumed_indices.push(*idx);
        }
        consumed_indices.sort_unstable();
        let min_idx = consumed_indices[0];
        if consumed_indices.len() != inits.len() - min_idx {
            continue;
        }
        let mut init_first = inits[min_idx].0;
        while init_first < source.len() && source[init_first].is_whitespace() {
            init_first += 1;
        }
        let replace_start = trim_span_start(source, init_first);

        // Determine indentation for `for` and body lines.
        let outer_indent = line_indent(source, do_start);
        let body_indent = {
            let first_non_ws = source[body_open + 1..body_close]
                .iter()
                .position(|c| !c.is_whitespace())
                .map(|p| body_open + 1 + p);
            if let Some(p) = first_non_ws {
                line_indent(source, p)
            } else {
                format!("{outer_indent}    ")
            }
        };

        // Slice the kept body text (everything before the first trailing step, trimmed of trailing blank indent).
        let step_abs_start = body_open + 1 + first_step_rel;
        let kept_body_end = trim_span_start(source, step_abs_start);
        let kept_body = st(&source[body_open + 1..kept_body_end]);
        let kept_body_trimmed = kept_body.trim_start_matches('\n');

        let mut replacement = String::new();
        replacement.push_str(&format!(
            "{outer_indent}for ({counter} = 0; {counter} < {count}; {counter}++) {{\n"
        ));
        // Preserve original init order for lockstep pointers.
        lockstep_ptrs.sort_by_key(|(idx, _, _)| *idx);
        for (_, var, rhs) in &lockstep_ptrs {
            let base = if rhs.contains('+') || rhs.contains('-') {
                format!("({rhs})")
            } else {
                rhs.clone()
            };
            replacement.push_str(&format!(
                "{body_indent}{var} = {base} + {counter} * {stride_raw};\n"
            ));
        }
        replacement.push_str(kept_body_trimmed);
        if !replacement.ends_with('\n') {
            replacement.push('\n');
        }
        replacement.push_str(&format!("{outer_indent}}}"));

        let replace_end = tail_end;
        let mut cand: Text = Vec::with_capacity(source.len());
        cand.extend_from_slice(&source[..replace_start]);
        cand.extend(cs(&replacement));
        cand.extend_from_slice(&source[replace_end..]);

        // Avoid unused helper warning if trim_span_end isn't needed; keep replacement clean.
        let _ = trim_span_end;

        if cand != source && !seen.contains(&cand) {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "strided_do_while_to_for.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STRIDED_DO_WHILE: &str = "\
void f(u8 *arg0) {
    s32 var_s2;
    u8 *var_s0;
    u8 *var_s1;
    void *temp_v0;

    var_s1 = arg0;
    var_s2 = 0;
    do {
        var_s0 = var_s1 + 0xC0C;
        temp_v0 = *(void **)(var_s1 + 0xDAC);
        func_a(var_s0, 20.0f);
        func_b(*(s32 *)(arg0 + 0x14), var_s0);
        var_s2 += 0x820;
        var_s1 += 0x820;
        var_s0 += 0x820;
    } while (var_s2 != 0x2080);
}
";

    #[test]
    fn rewrites_strided_do_while_with_lockstep_and_dead_derived_ptr() {
        let got = variants(&cs(STRIDED_DO_WHILE), &cs("f"));
        assert_eq!(got.len(), 1);
        assert_eq!(st(&got[0].0), FAMILY);
        let out = st(&got[0].1);
        assert!(out.contains("for (var_s2 = 0; var_s2 < 4; var_s2++) {"), "{out}");
        assert!(out.contains("var_s1 = arg0 + var_s2 * 0x820;"), "{out}");
        assert!(out.contains("var_s0 = var_s1 + 0xC0C;"), "{out}");
        assert!(!out.contains("var_s2 += 0x820;"), "{out}");
        assert!(!out.contains("var_s1 += 0x820;"), "{out}");
        assert!(!out.contains("var_s0 += 0x820;"), "{out}");
        assert!(!out.contains("} while"), "{out}");
    }

    #[test]
    fn rewrites_lt_bound_without_dead_ptr() {
        let src = "\
void g(u8 *base) {
    s32 off;
    u8 *p;

    off = 0;
    p = base + 0x10;
    do {
        use_ptr(p);
        p += 0x40;
        off += 0x40;
    } while (off < 0x100);
}
";
        let got = variants(&cs(src), &cs("g"));
        assert_eq!(got.len(), 1);
        let out = st(&got[0].1);
        assert!(out.contains("for (off = 0; off < 4; off++) {"), "{out}");
        assert!(out.contains("p = (base + 0x10) + off * 0x40;"), "{out}");
        assert!(!out.contains("p += 0x40;"), "{out}");
    }

    #[test]
    fn skips_when_counter_used_in_body_or_after_loop() {
        let used_in_body = "\
void h(u8 *base) {
    s32 off;
    u8 *p;
    off = 0;
    p = base;
    do {
        use_both(p, off);
        p += 0x40;
        off += 0x40;
    } while (off != 0x100);
}
";
        assert!(variants(&cs(used_in_body), &cs("h")).is_empty());

        let used_after = "\
s32 k(u8 *base) {
    s32 off;
    u8 *p;
    off = 0;
    p = base;
    do {
        use_ptr(p);
        p += 0x40;
        off += 0x40;
    } while (off != 0x100);
    return off;
}
";
        assert!(variants(&cs(used_after), &cs("k")).is_empty());
    }

    #[test]
    fn skips_non_divisible_limit_or_continue() {
        let bad_limit = "\
void m(u8 *base) {
    s32 off;
    off = 0;
    do {
        tick();
        off += 0x40;
    } while (off != 0x50);
}
";
        assert!(variants(&cs(bad_limit), &cs("m")).is_empty());

        let has_continue = "\
void n(u8 *base) {
    s32 off;
    off = 0;
    do {
        if (check()) continue;
        off += 0x40;
    } while (off != 0x100);
}
";
        assert!(variants(&cs(has_continue), &cs("n")).is_empty());
    }
}
