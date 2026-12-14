//! Rust-only repair: rewrite `(expr != 0) == 0` to `!(expr != 0)` (and inline m2c flag locals).
//!
//! Under IDO 5.3 `-O2`, `(expr != 0) == 0` materializes `sltu $tN, $zero, $v0; sltiu $v0, $tN, 1`
//! and burns an extra round-robin temp register (`$t(N+1)`), shifting every later temp register up
//! by +1 per occurrence. Writing `!(expr != 0)` (or `(!(expr != 0)) != 0` inside an `if` condition
//! so the frontend does not invert `sltiu; beqz` into `bnez`) emits the exact same `sltu`/`sltiu`
//! pair while burning only one temp register (`$tN`).
//!
//! When m2c also hoisted `(expr != 0) == 0` into a flag local (`s32 var_v0; var_v0 = (expr != 0) == 0;`
//! with optional recomputation after a call block), declaring `var_v0` reserves an extra 4-byte IDO
//! top-of-frame slot. Inlining `var_v0` as `((!(expr != 0)) != 0)` and dropping its declaration both
//! fixes the IDO 5.3 temp counter and removes the extra frame slot in one step.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_not_nonzero_compare",
    families: &["ido_not_nonzero_compare"],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_not_nonzero_compare";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
}

fn balanced_parens(s: &str) -> bool {
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

fn prev_non_ws_idx(chars: &[char], idx: usize) -> Option<usize> {
    let mut i = idx;
    while i > 0 {
        i -= 1;
        if !chars[i].is_whitespace() {
            return Some(i);
        }
    }
    None
}

fn next_non_ws_idx(chars: &[char], idx: usize) -> Option<usize> {
    let mut i = idx;
    while i < chars.len() {
        if !chars[i].is_whitespace() {
            return Some(i);
        }
        i += 1;
    }
    None
}

fn matching_open_paren(chars: &[char], close_idx: usize) -> Option<usize> {
    if chars.get(close_idx) != Some(&')') {
        return None;
    }
    let mut depth = 0i32;
    let mut i = close_idx + 1;
    while i > 0 {
        i -= 1;
        match chars[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

/// Check if `inner` (trimmed, balanced parens) has a top-level `!= 0` at the end
/// and no top-level `&&`, `||`, `,`, `?`, `:`, or bare `=`.
fn is_nonzero_compare(inner: &str) -> bool {
    let s = inner.trim();
    if s.is_empty() || !balanced_parens(s) {
        return false;
    }
    let bytes = s.as_bytes();
    let mut depth = 0i32;
    let mut i = 0;
    let mut last_ne: Option<usize> = None;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 => {
                if i + 1 < bytes.len() {
                    let pair = &bytes[i..i + 2];
                    if pair == b"&&" || pair == b"||" || pair == b"==" {
                        return false;
                    }
                    if pair == b"!=" {
                        if last_ne.is_some() {
                            return false;
                        }
                        last_ne = Some(i);
                        i += 2;
                        continue;
                    }
                }
                if matches!(bytes[i], b',' | b'?' | b':' | b'=') {
                    return false;
                }
            }
            _ => {}
        }
        i += 1;
    }
    let Some(ne_pos) = last_ne else {
        return false;
    };
    let rhs = s[ne_pos + 2..].trim();
    rhs == "0" || rhs == "0U" || rhs == "0u"
}

fn strip_outer_parens(s: &str) -> &str {
    let mut cur = s.trim();
    while cur.starts_with('(') && cur.ends_with(')') {
        let inner = &cur[1..cur.len() - 1];
        if balanced_parens(inner) {
            cur = inner.trim();
        } else {
            break;
        }
    }
    cur
}

fn line_span(chars: &[char], start: usize, end: usize) -> (usize, usize) {
    let mut s = start;
    while s > 0 && chars[s - 1] != '\n' {
        if !chars[s - 1].is_whitespace() {
            return (start, end);
        }
        s -= 1;
    }
    let mut e = end;
    while e < chars.len() && chars[e] != '\n' {
        if !chars[e].is_whitespace() {
            return (start, end);
        }
        e += 1;
    }
    if e < chars.len() && chars[e] == '\n' {
        e += 1;
    }
    (s, e)
}

fn is_ident_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn collect_flag_local_inline(
    source: &[char],
    clean: &[char],
    opening: usize,
    end: usize,
) -> Vec<Vec<char>> {
    let mut out = vec![];
    // Match scalar integer local declarations: `s32 var_v0;` / `int var_v0;` / `u32 var_v0;`
    let decl_pat = re(r"\b(?:s32|u32|int|s16|u16|s8|u8)\s+([A-Za-z_][A-Za-z0-9_]*)\s*;");
    for dm in finditer(&decl_pat, clean, opening, end) {
        let decl_start = dm[0].unwrap();
        let decl_end = dm[1].unwrap();
        let var_start = dm[2].unwrap();
        let var_end = dm[3].unwrap();
        let var_name = to_string(&clean[var_start..var_end]);

        // Find all occurrences of `var_name` inside the function body after the declaration.
        let id_pat = re(&format!(r"\b{}\b", regex_escape(&var_name)));
        let mut assign_spans: Vec<(usize, usize)> = vec![];
        let mut rhs_expr: Option<String> = None;
        let mut read_spans: Vec<(usize, usize, bool)> = vec![]; // (start, end, has_ne0)
        let mut bad = false;

        for om in finditer(&id_pat, clean, decl_end, end) {
            let os = om[0].unwrap();
            let oe = om[1].unwrap();

            // Check if address-taken (`&var`) or member access (`.var` / `->var`).
            if let Some(p) = prev_non_ws_idx(clean, os) {
                if clean[p] == '&' || clean[p] == '.' {
                    bad = true;
                    break;
                }
                if clean[p] == '>' && p > 0 && clean[p - 1] == '-' {
                    bad = true;
                    break;
                }
            }

            // Check if this is an assignment `var = ...;`
            if let Some(n) = next_non_ws_idx(clean, oe) {
                if clean[n] == '=' && clean.get(n + 1) != Some(&'=') {
                    // Must be a full statement `var = RHS;`
                    let mut semi = n + 1;
                    while semi < end && clean[semi] != ';' {
                        if clean[semi] == '{' || clean[semi] == '}' {
                            bad = true;
                            break;
                        }
                        semi += 1;
                    }
                    if bad || semi >= end {
                        bad = true;
                        break;
                    }
                    // Verify `os` is start of statement (preceded by `;`, `{`, or `}`).
                    if let Some(p) = prev_non_ws_idx(clean, os) {
                        if !matches!(clean[p], ';' | '{' | '}') {
                            bad = true;
                            break;
                        }
                    }
                    let rhs_raw = to_string(&clean[n + 1..semi]);
                    let rhs_t = strip_outer_parens(&rhs_raw);
                    // Must be `(<inner>) == 0` where `<inner>` is `<expr> != 0`.
                    let Some(eq_idx) = rhs_t.rfind("==") else {
                        bad = true;
                        break;
                    };
                    let eq_rhs = rhs_t[eq_idx + 2..].trim();
                    if eq_rhs != "0" && eq_rhs != "0U" && eq_rhs != "0u" {
                        bad = true;
                        break;
                    }
                    let eq_lhs = strip_outer_parens(&rhs_t[..eq_idx]);
                    if !is_nonzero_compare(eq_lhs) {
                        bad = true;
                        break;
                    }
                    let norm_lhs: String = eq_lhs.split_whitespace().collect::<Vec<_>>().join(" ");
                    if let Some(ref prev) = rhs_expr {
                        if prev != &norm_lhs {
                            bad = true;
                            break;
                        }
                    } else {
                        rhs_expr = Some(norm_lhs);
                    }
                    let (ls, le) = line_span(clean, os, semi + 1);
                    assign_spans.push((ls, le));
                    continue;
                }
                // Reject compound assignments / inc / dec (`+=`, `++`, `--`).
                if matches!(clean[n], '+' | '-' | '*' | '/' | '%' | '&' | '|' | '^')
                    && clean.get(n + 1) == Some(&'=')
                {
                    bad = true;
                    break;
                }
                if (clean[n] == '+' && clean.get(n + 1) == Some(&'+'))
                    || (clean[n] == '-' && clean.get(n + 1) == Some(&'-'))
                {
                    bad = true;
                    break;
                }
            }

            // Read site: check if followed by `!= 0`.
            let mut read_end = oe;
            let mut has_ne0 = false;
            if let Some(n) = next_non_ws_idx(clean, oe) {
                if clean[n] == '!' && clean.get(n + 1) == Some(&'=') {
                    if let Some(z) = next_non_ws_idx(clean, n + 2) {
                        if clean[z] == '0' && !clean.get(z + 1).copied().map(is_ident_char).unwrap_or(false) {
                            read_end = z + 1;
                            has_ne0 = true;
                        }
                    }
                }
            }
            read_spans.push((os, read_end, has_ne0));
        }

        if bad || assign_spans.is_empty() || read_spans.is_empty() {
            continue;
        }
        let Some(inner_cmp) = rhs_expr else {
            continue;
        };
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![];
        let (ds, de) = line_span(clean, decl_start, decl_end);
        edits.push((ds, de, vec![]));
        for (as_, ae) in assign_spans {
            edits.push((as_, ae, vec![]));
        }
        let repl = cs(&format!("((!({inner_cmp})) != 0)"));
        for (rs, re_, _) in read_spans {
            edits.push((rs, re_, repl.clone()));
        }
        edits.sort_by_key(|(s, _, _)| *s);
        // Ensure non-overlapping
        if edits.windows(2).all(|w| w[0].1 <= w[1].0) {
            out.push(edit(source, &edits));
        }
    }
    out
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

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut push = |cand: Vec<char>| {
        if cand != source && seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    // 1. Direct `(expr != 0) == 0` -> `(!(expr != 0))` (and `((!(expr != 0)) != 0)` if not already `!= 0`).
    let pat = re(r"==\s*0[uU]?(?![0-9A-Za-z_xX])");
    let mut edits_plain: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut edits_ne0: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&pat, clean, part.opening, part.end) {
        let eq_start = m[0].unwrap();
        let eq_end = m[1].unwrap();
        let Some(close_idx) = prev_non_ws_idx(clean, eq_start) else {
            continue;
        };
        if close_idx < part.opening || clean[close_idx] != ')' {
            continue;
        }
        let Some(open_idx) = matching_open_paren(clean, close_idx) else {
            continue;
        };
        if open_idx < part.opening {
            continue;
        }
        let inner = to_string(&clean[open_idx + 1..close_idx]);
        let trimmed = inner.trim();
        if !is_nonzero_compare(trimmed) {
            continue;
        }
        let repl_plain = cs(&format!("(!({trimmed}))"));
        push(edit(source, &[(open_idx, eq_end, repl_plain.clone())]));
        edits_plain.push((open_idx, eq_end, repl_plain));

        let repl_ne0 = cs(&format!("((!({trimmed})) != 0)"));
        edits_ne0.push((open_idx, eq_end, repl_ne0));
    }

    if edits_plain.len() > 1 {
        push(edit(source, &edits_plain));
    }
    if !edits_ne0.is_empty() {
        // Also offer wrapping with `!= 0` when not already wrapped (e.g. `if (((x != 0) == 0) && ...)`).
        let already_ne0 = edits_ne0.iter().all(|(_, e, _)| {
            next_non_ws_idx(clean, *e)
                .and_then(|i| {
                    let j = if clean[i] == ')' {
                        next_non_ws_idx(clean, i + 1)?
                    } else {
                        i
                    };
                    Some(clean[j] == '!' && clean.get(j + 1) == Some(&'='))
                })
                .unwrap_or(false)
        });
        if !already_ne0 {
            push(edit(source, &edits_ne0));
        }
    }

    // 2. Inline m2c flag locals `s32 var_v0; var_v0 = (expr != 0) == 0; if (var_v0 != 0 ...)`
    for cand in collect_flag_local_inline(source, clean, part.opening, part.end) {
        push(cand);
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_not_nonzero_compare.variants" => {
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
    fn rewrites_direct_nonzero_eq_zero() {
        let src = cs(
            "void f(u8 *p, f32 a) {\n    if (((((p[0] != 0) == 0) != 0) && (894.0f < a)) {\n        p[1] = 1;\n    }\n    if (((((p[0] != 0) == 0) != 0) && (899.0f <= a)) {\n        p[1] = 2;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res
            .iter()
            .any(|(_, c)| to_string(c).matches("(!(p[0] != 0))").count() == 2));
    }

    #[test]
    fn inlines_m2c_flag_local_to_not_nonzero_ne_zero() {
        let src = cs(
            "void f(u8 *p, f32 a) {\n    s32 var_v0;\n    var_v0 = (p[0] != 0) == 0;\n    if ((var_v0 != 0) && (894.0f < a)) {\n        bar();\n        var_v0 = (p[0] != 0) == 0;\n    }\n    if ((var_v0 != 0) && (899.0f <= a)) {\n        p[1] = 1;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.iter().any(|(_, c)| {
            let s = to_string(c);
            !s.contains("var_v0")
                && s.matches("((!(p[0] != 0)) != 0)").count() == 2
        }));
    }

    #[test]
    fn ignores_plain_eq_zero() {
        let src = cs("void f(u8 *p) {\n    if (p[0] == 0) {\n        p[1] = 1;\n    }\n}\n");
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
