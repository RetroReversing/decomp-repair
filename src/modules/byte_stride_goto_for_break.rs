//! Rust-only repair: rewrite a byte-strided counted `goto` loop with a guarded body
//! into an element-indexed `for` loop with an early `break`.
//!
//! m2c emits counted loops with an early exit as:
//! ```c
//!     var = 0;
//! loop_L:
//!     elem = *(s16 *)((s8 *)base + var);
//!     if (elem >= 0) {
//!         body();
//!         var += 2;
//!         if (var != 0x18) {
//!             goto loop_L;
//!         }
//!     }
//! ```
//! Under IDO 7.1 `-O2`, keeping `var = 0;` as a standalone statement before `loop_L:`
//! schedules `move $s0, $zero` inside an earlier `lui`/`lwc1` float constant load,
//! whereas writing the original element-indexed `for (var = 0; var < 12; var++)` with
//! `((s16 *)(base))[var]` and `if (elem < 0) { break; }` lets IDO strength-reduce the
//! induction variable in the loop preheader and place `move $s0, $zero` after the
//! hoisted `lwc1` load (60 -> 0 on `func_802F89A4` in `aero-fighters-assaul`).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "byte_stride_goto_for_break",
    families: &["byte_stride_goto_for_break"],
    needs: &["source", "name"],
    order: 84,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "byte_stride_goto_for_break";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn regex_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        if matches!(
            ch,
            '\\' | '.' | '+' | '*' | '?' | '(' | ')' | '|' | '[' | ']' | '{' | '}' | '^' | '$'
        ) {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn parse_int_lit(raw: &str) -> Option<u64> {
    let s = raw.trim().trim_end_matches(['u', 'U', 'l', 'L']);
    if let Some(hex) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        u64::from_str_radix(hex, 16).ok()
    } else {
        s.parse::<u64>().ok()
    }
}

fn type_size(ty: &str) -> Option<u64> {
    let norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
    match norm.as_str() {
        "s16" | "u16" | "short" | "signed short" | "unsigned short" => Some(2),
        "s32" | "u32" | "f32" | "int" | "signed int" | "unsigned int" | "float" | "void *" => {
            Some(4)
        }
        "s64" | "u64" | "f64" | "double" | "long long" | "unsigned long long" => Some(8),
        _ => None,
    }
}

fn matching_delim(chars: &[char], open_idx: usize, open: char, close: char) -> Option<usize> {
    if chars.get(open_idx) != Some(&open) {
        return None;
    }
    let mut depth = 0i32;
    for (i, &ch) in chars.iter().enumerate().skip(open_idx) {
        if ch == open {
            depth += 1;
        } else if ch == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

fn line_indent(source: &[char], pos: usize) -> String {
    let mut start = pos;
    while start > 0 && source[start - 1] != '\n' {
        start -= 1;
    }
    let mut end = start;
    while end < pos && (source[end] == ' ' || source[end] == '\t') {
        end += 1;
    }
    to_string(&source[start..end])
}

/// Invert a simple C condition for `if (<inv>) { break; }`.
fn invert_condition(cond: &str) -> String {
    let trimmed = cond.trim();
    let bytes = trimmed.as_bytes();
    let mut depth = 0i32;
    let mut op_pos: Option<(usize, usize, &str)> = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 => {
                if i + 1 < bytes.len() {
                    let two = &bytes[i..i + 2];
                    if two == b"&&" || two == b"||" {
                        return format!("!({trimmed})");
                    }
                    let inv = match two {
                        b">=" => Some("<"),
                        b"<=" => Some(">"),
                        b"==" => Some("!="),
                        b"!=" => Some("=="),
                        _ => None,
                    };
                    if let Some(inv_op) = inv {
                        if op_pos.is_some() {
                            return format!("!({trimmed})");
                        }
                        op_pos = Some((i, i + 2, inv_op));
                        i += 2;
                        continue;
                    }
                }
                if bytes[i] == b'>' || bytes[i] == b'<' {
                    // Skip `->` or `<<` / `>>`.
                    let prev = if i > 0 { bytes[i - 1] } else { 0 };
                    let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
                    if !(bytes[i] == b'>' && prev == b'-')
                        && next != bytes[i]
                        && prev != bytes[i]
                    {
                        if op_pos.is_some() {
                            return format!("!({trimmed})");
                        }
                        let inv_op = if bytes[i] == b'>' { "<=" } else { ">=" };
                        op_pos = Some((i, i + 1, inv_op));
                    }
                }
            }
            _ => {}
        }
        i += 1;
    }
    if let Some((s, e, inv_op)) = op_pos {
        let lhs = trimmed[..s].trim();
        let rhs = trimmed[e..].trim();
        format!("{lhs} {inv_op} {rhs}")
    } else {
        format!("!({trimmed})")
    }
}

/// Rewrite every `*(T *)((s8|u8|char *)BASE + VAR)` or `*(T *)(BASE + VAR)` where `sizeof(T) == stride`
/// into `((T *)(BASE))[VAR]`. Returns `(rewritten, count)`.
fn rewrite_byte_offset_derefs(text: &str, var: &str, stride: u64) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let pat = re(r"\*\s*\(\s*([A-Za-z_][A-Za-z0-9_\s]*?)\s*\*\s*\)\s*\(");
    let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&pat, &chars, 0, chars.len()) {
        let full_start = m[0].unwrap();
        let open_paren = m[1].unwrap() - 1;
        let ty_s = m[2].unwrap();
        let ty_e = m[3].unwrap();
        let ty = to_string(&chars[ty_s..ty_e]);
        let ty_norm: String = ty.split_whitespace().collect::<Vec<_>>().join(" ");
        if type_size(&ty_norm) != Some(stride) {
            continue;
        }
        let Some(close_paren) = matching_delim(&chars, open_paren, '(', ')') else {
            continue;
        };
        let inner = to_string(&chars[open_paren + 1..close_paren]);
        // Find top-level `+` whose RHS is `var` (possibly parenthesized).
        let ib = inner.as_bytes();
        let mut depth = 0i32;
        let mut plus_idx = None;
        for (idx, &b) in ib.iter().enumerate() {
            match b {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth -= 1,
                b'+' if depth == 0 => {
                    plus_idx = Some(idx);
                }
                _ => {}
            }
        }
        let Some(p) = plus_idx else {
            continue;
        };
        let mut lhs = inner[..p].trim();
        let rhs = inner[p + 1..].trim().trim_matches(|c| c == '(' || c == ')').trim();
        if rhs != var {
            continue;
        }
        // Strip leading byte-pointer cast `(s8 *)` / `(u8 *)` / `(char *)`.
        for prefix in ["(s8 *)", "(u8 *)", "(char *)", "(s8*)", "(u8*)", "(char*)"] {
            if let Some(rest) = lhs.strip_prefix(prefix) {
                lhs = rest.trim();
                break;
            }
        }
        let repl = format!("(({ty_norm} *)({lhs}))[{var}]");
        edits.push((full_start, close_paren + 1, cs(&repl)));
    }
    let count = edits.len();
    if count == 0 {
        return (text.to_string(), 0);
    }
    // Keep only non-overlapping edits (outermost first).
    edits.sort_by_key(|(s, _, _)| *s);
    let mut filtered: Vec<(usize, usize, Vec<char>)> = vec![];
    for e in edits {
        if filtered.last().map_or(true, |prev| prev.1 <= e.0) {
            filtered.push(e);
        }
    }
    let final_count = filtered.len();
    (to_string(&edit(&chars, &filtered)), final_count)
}

fn count_ident_occurrences(text: &str, ident: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let pat = re(&format!(r"\b{}\b", regex_escape(ident)));
    finditer(&pat, &chars, 0, chars.len()).len()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1);

    // Match `var = 0;\nLABEL:`
    let head_pat = re(
        r"\b([A-Za-z_][A-Za-z0-9_]*)\s*=\s*0[uU]?\s*;\s*\n\s*([A-Za-z_][A-Za-z0-9_]*)\s*:",
    );
    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for m in finditer(&head_pat, clean, body_start, body_end) {
        let init_start = m[0].unwrap();
        let after_label = m[1].unwrap();
        let var = to_string(&clean[m[2].unwrap()..m[3].unwrap()]);
        let label = to_string(&clean[m[4].unwrap()..m[5].unwrap()]);

        // Find the `goto <label>;` in the function; must appear exactly once.
        let goto_pat = re(&format!(r"\bgoto\s+{}\s*;", regex_escape(&label)));
        let gotos = finditer(&goto_pat, clean, body_start, body_end);
        if gotos.len() != 1 {
            continue;
        }
        let goto_start = gotos[0][0].unwrap();
        if goto_start <= after_label {
            continue;
        }

        // Find the first `if (` after `after_label` whose `{ ... }` encloses `goto_start`.
        let if_pat = re(r"\bif\s*\(");
        let mut outer_if: Option<(usize, usize, usize, usize)> = None;
        for im in finditer(&if_pat, clean, after_label, goto_start) {
            let if_start = im[0].unwrap();
            let open_p = im[1].unwrap() - 1;
            let Some(close_p) = matching_delim(clean, open_p, '(', ')') else {
                continue;
            };
            let mut b = close_p + 1;
            while b < body_end && clean[b].is_whitespace() {
                b += 1;
            }
            if clean.get(b) != Some(&'{') {
                continue;
            }
            let Some(close_b) = matching_delim(clean, b, '{', '}') else {
                continue;
            };
            if close_b > goto_start {
                outer_if = Some((if_start, open_p, close_p, close_b));
                break;
            }
        }
        let Some((if_start, open_p, close_p, outer_close_b)) = outer_if else {
            continue;
        };

        // Extract outer `if` body and check its tail:
        // `var += STRIDE; if (var != LIMIT) { goto LABEL; }` (or `<`).
        let mut outer_open_b = close_p + 1;
        while outer_open_b < outer_close_b && clean[outer_open_b] != '{' {
            outer_open_b += 1;
        }
        let outer_body_clean = to_string(&clean[outer_open_b + 1..outer_close_b]);
        let outer_body_src = to_string(&source[outer_open_b + 1..outer_close_b]);

        let tail_pat = re(&format!(
            r"\b{v}\s*\+=\s*(0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?\s*;\s*if\s*\(\s*{v}\s*(?:!=|<)\s*(0[xX][0-9A-Fa-f]+|[0-9]+)[uU]?\s*\)\s*\{{\s*goto\s+{l}\s*;\s*\}}\s*$",
            v = regex_escape(&var),
            l = regex_escape(&label),
        ));
        let outer_body_chars: Vec<char> = outer_body_clean.chars().collect();
        let tail_matches = finditer(&tail_pat, &outer_body_chars, 0, outer_body_chars.len());
        let Some(tm) = tail_matches.first()
        else {
            continue;
        };
        let tail_start_in_body = tm[0].unwrap();
        let stride_str = to_string(&outer_body_chars[tm[2].unwrap()..tm[3].unwrap()]);
        let limit_str = to_string(&outer_body_chars[tm[4].unwrap()..tm[5].unwrap()]);
        let (Some(stride), Some(limit)) = (parse_int_lit(&stride_str), parse_int_lit(&limit_str))
        else {
            continue;
        };
        if stride <= 1 || limit == 0 || limit % stride != 0 {
            continue;
        }
        let count_n = limit / stride;

        // Check `var` is not used after `outer_close_b` (simple safety check: zero occurrences after loop).
        let after_loop_text = to_string(&clean[outer_close_b + 1..body_end]);
        if count_ident_occurrences(&after_loop_text, &var) > 0 {
            continue;
        }

        // Rewrite byte-offset derefs in both leading statements (between `LABEL:` and `if`)
        // and the inner body (before `var += STRIDE;`).
        let lead_src = to_string(&source[after_label..if_start]);
        let body_prefix_src: String = outer_body_src.chars().take(tail_start_in_body).collect();

        let (lead_rw, n1) = rewrite_byte_offset_derefs(&lead_src, &var, stride);
        let (body_rw, n2) = rewrite_byte_offset_derefs(&body_prefix_src, &var, stride);
        if n1 + n2 == 0 {
            continue;
        }

        // Verify no remaining bare uses of `var` other than the rewritten `[var]` subscripts.
        let combined_rw = format!("{lead_rw}\n{body_rw}");
        let total_var_uses = count_ident_occurrences(&combined_rw, &var);
        if total_var_uses != n1 + n2 {
            continue;
        }

        let cond_src = to_string(&source[open_p + 1..close_p]);
        let inv_cond = invert_condition(&cond_src);
        let indent = line_indent(source, init_start);
        let indent1 = format!("{indent}    ");
        let indent2 = format!("{indent}        ");

        let mut replacement = format!("for ({var} = 0; {var} < {count_n}; {var}++) {{\n");
        for line in lead_rw.lines() {
            let t = line.trim();
            if !t.is_empty() {
                replacement.push_str(&format!("{indent1}{t}\n"));
            }
        }
        replacement.push_str(&format!("{indent1}if ({inv_cond}) {{\n"));
        replacement.push_str(&format!("{indent2}break;\n"));
        replacement.push_str(&format!("{indent1}}}\n"));
        for line in body_rw.lines() {
            let t = line.trim();
            if !t.is_empty() {
                replacement.push_str(&format!("{indent1}{t}\n"));
            }
        }
        replacement.push_str(&format!("{indent}}}"));

        let cand = edit(source, &[(init_start, outer_close_b + 1, cs(&replacement))]);
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_stride_goto_for_break.variants" => {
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
    fn rewrites_halfword_byte_stride_goto_loop_to_indexed_for_break() {
        let src = cs(
            "void func_802F89A4(s8 *arg0) {\n\
    f32 temp_fs0;\n\
    s16 temp_a1;\n\
    s32 temp_s2;\n\
    s32 var_s0;\n\
    temp_fs0 = 0.05f;\n\
    var_s0 = 0;\n\
loop_3:\n\
    temp_a1 = *(s16 *)((s8 *)*(s8 **)(arg0 + 0x48) + var_s0);\n\
    if (temp_a1 >= 0) {\n\
        func_80302908((void *)temp_s2, (s32)temp_a1, temp_fs0, 1.0f);\n\
        var_s0 += 2;\n\
        if (var_s0 != 0x18) {\n\
            goto loop_3;\n\
        }\n\
    }\n\
    func_803029FC(temp_s2);\n\
}\n",
        );
        let res = variants(&src, &cs("func_802F89A4"));
        assert_eq!(res.len(), 1);
        assert_eq!(to_string(&res[0].0), FAMILY);
        let out = to_string(&res[0].1);
        assert!(out.contains("for (var_s0 = 0; var_s0 < 12; var_s0++) {"));
        assert!(out.contains("temp_a1 = ((s16 *)(*(s8 **)(arg0 + 0x48)))[var_s0];"));
        assert!(out.contains("if (temp_a1 < 0) {"));
        assert!(out.contains("break;"));
        assert!(!out.contains("loop_3"));
    }

    #[test]
    fn skips_when_stride_does_not_match_element_type() {
        let src = cs(
            "void f(s8 *p) {\n\
    s32 x;\n\
    s32 i;\n\
    i = 0;\n\
loop_1:\n\
    x = *(s32 *)((s8 *)p + i);\n\
    if (x != 0) {\n\
        bar(x);\n\
        i += 2;\n\
        if (i != 0x10) {\n\
            goto loop_1;\n\
        }\n\
    }\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }

    #[test]
    fn skips_when_counter_is_used_after_loop() {
        let src = cs(
            "s32 f(s8 *p) {\n\
    s16 x;\n\
    s32 i;\n\
    i = 0;\n\
loop_1:\n\
    x = *(s16 *)((s8 *)p + i);\n\
    if (x >= 0) {\n\
        bar(x);\n\
        i += 2;\n\
        if (i != 0x10) {\n\
            goto loop_1;\n\
        }\n\
    }\n\
    return i;\n\
}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
