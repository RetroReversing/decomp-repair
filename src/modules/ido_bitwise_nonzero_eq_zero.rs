//! Rust-only repair: expand `(expr == 0)` inside a bitwise `&` or `|` expression into
//! `((expr != 0) == 0)` (and `!(expr != 0)`).
//!
//! Under IDO 7.1 `-O2`, `a & (b == 0)` compiles to `sltiu $t0, $t8, 1; and $t1, $t7, $t0`.
//! When the original C normalized `b` to a boolean before negating it (e.g. `a & ((b != 0) == 0)`
//! or `a & !(b != 0)`), IDO materializes `sltu $t0, $zero, $t8; sltiu $t1, $t0, 1; and $t2, $t7, $t1`.
//! Both forms emit the extra `sltu` instruction, while `((expr != 0) == 0)` allocates round-robin
//! temp registers (`$t8/$t0/$t1/$t2`) instead of reusing `$v0` (`!(expr != 0)`).
//!
//! Case: `aero-fighters-assaul` `func_8029A5B0` (IDO 7.1 `-O2 -mips2`, 539 insns):
//! `m14B9 & (m1520 == 0)` -> `m14B9 & ((m1520 != 0) == 0)` supplies the missing `sltu $t0, $zero, $t8`
//! and eliminates all 7 trailing register-allocation mismatches (combined with stack layout fixes: 149 -> 0).

use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_bitwise_nonzero_eq_zero",
    families: &["ido_bitwise_nonzero_eq_zero"],
    needs: &["source", "name"],
    order: 87,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_bitwise_nonzero_eq_zero";

fn to_string(slice: &[char]) -> String {
    slice.iter().collect()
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

fn enclosing_open_paren(chars: &[char], pos: usize, limit: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut i = pos;
    while i > limit {
        i -= 1;
        match chars[i] {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            ';' | '{' | '}' if depth == 0 => return None,
            _ => {}
        }
    }
    None
}

fn is_single_bitwise_op_before(chars: &[char], open_idx: usize) -> bool {
    let Some(i) = prev_non_ws_idx(chars, open_idx) else {
        return false;
    };
    let ch = chars[i];
    if ch != '&' && ch != '|' {
        return false;
    }
    if i > 0 && chars[i - 1] == ch {
        return false;
    }
    if i + 1 < chars.len() && (chars[i + 1] == ch || chars[i + 1] == '=') {
        return false;
    }
    true
}

fn is_single_bitwise_op_after(chars: &[char], close_idx: usize) -> bool {
    let Some(i) = next_non_ws_idx(chars, close_idx + 1) else {
        return false;
    };
    let ch = chars[i];
    if ch != '&' && ch != '|' {
        return false;
    }
    if i > 0 && chars[i - 1] == ch {
        return false;
    }
    if i + 1 < chars.len() && (chars[i + 1] == ch || chars[i + 1] == '=') {
        return false;
    }
    true
}

fn has_top_level_disallowed(s: &str) -> bool {
    let chars: Vec<char> = s.chars().collect();
    let mut depth = 0i32;
    let mut i = 0;
    while i < chars.len() {
        match chars[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return true;
                }
            }
            ';' | ',' | '?' | ':' if depth == 0 => return true,
            '&' | '|' if depth == 0 && i + 1 < chars.len() && chars[i + 1] == chars[i] => {
                return true;
            }
            '=' | '!' | '<' | '>' if depth == 0 => return true,
            _ => {}
        }
        i += 1;
    }
    depth != 0
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    let mut seen: Vec<Vec<char>> = vec![];
    let mut push = |cand: Vec<char>| {
        if cand != source && !seen.contains(&cand) {
            seen.push(cand.clone());
            out.push((cs(FAMILY), cand));
        }
    };

    let pat = re(r"==\s*0[uU]?(?![0-9A-Za-z_xX])");
    let mut all_eq_zero: Vec<(usize, usize, Vec<char>)> = vec![];
    let mut all_not_ne: Vec<(usize, usize, Vec<char>)> = vec![];

    for m in finditer(&pat, clean, part.opening, part.end) {
        let eq_start = m[0].unwrap();
        let eq_end = m[1].unwrap();
        let Some(close_idx) = next_non_ws_idx(clean, eq_end) else {
            continue;
        };
        if close_idx >= part.end || clean[close_idx] != ')' {
            continue;
        }
        let Some(open_idx) = enclosing_open_paren(clean, eq_start, part.opening) else {
            continue;
        };
        if !is_single_bitwise_op_before(clean, open_idx)
            && !is_single_bitwise_op_after(clean, close_idx)
        {
            continue;
        }
        let lhs = to_string(&clean[open_idx + 1..eq_start]);
        let trimmed = lhs.trim();
        if trimmed.is_empty() || has_top_level_disallowed(trimmed) {
            continue;
        }
        // Skip if lhs itself is already a `!= 0` or `== 0` comparison in parens.
        if trimmed.ends_with(')')
            && (trimmed.contains("!= 0") || trimmed.contains("== 0"))
        {
            let inner = trimmed.trim_start_matches('(').trim_end_matches(')').trim();
            if inner.ends_with("!= 0") || inner.ends_with("== 0") {
                continue;
            }
        }

        let repl_eq_zero = cs(&format!("(({trimmed} != 0) == 0)"));
        push(edit(source, &[(open_idx, close_idx + 1, repl_eq_zero.clone())]));
        all_eq_zero.push((open_idx, close_idx + 1, repl_eq_zero));

        let repl_not_ne = cs(&format!("!({trimmed} != 0)"));
        push(edit(source, &[(open_idx, close_idx + 1, repl_not_ne.clone())]));
        all_not_ne.push((open_idx, close_idx + 1, repl_not_ne));
    }

    if all_eq_zero.len() > 1 {
        push(edit(source, &all_eq_zero));
    }
    if all_not_ne.len() > 1 {
        push(edit(source, &all_not_ne));
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_bitwise_nonzero_eq_zero.variants" => {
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
    fn rewrites_bitwise_and_eq_zero_to_nonzero_eq_zero() {
        let src = cs(
            "void f(u8 *p) {\n    if ((p[0]) & ((p[1]) == 0)) {\n        p[1] = 1;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res
            .iter()
            .any(|(_, c)| to_string(c).contains("& (((p[1]) != 0) == 0)")));
        assert!(res
            .iter()
            .any(|(_, c)| to_string(c).contains("& !((p[1]) != 0)")));
    }

    #[test]
    fn rewrites_lhs_bitwise_or_eq_zero() {
        let src = cs(
            "void f(u8 *p) {\n    if ((p[1] == 0) | p[0]) {\n        p[1] = 1;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res
            .iter()
            .any(|(_, c)| to_string(c).contains("((p[1] != 0) == 0) | p[0]")));
    }

    #[test]
    fn ignores_logical_and_and_already_rewritten() {
        let src = cs(
            "void f(u8 *p) {\n    if (p[0] && (p[1] == 0)) {\n        p[1] = 1;\n    }\n    if (p[0] & ((p[1] != 0) == 0)) {\n        p[1] = 2;\n    }\n}\n",
        );
        let res = variants(&src, &cs("f"));
        assert!(res.is_empty());
    }
}
