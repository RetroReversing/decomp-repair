//! Rust-only repair: wrap a float literal operand of `+` or `*` in `(0, K)` on the LHS.
//!
//! Under IDO 5.3 `-O2`, the C front-end (`cfe`) canonicalizes `K + expr` (and `expr + K`)
//! by placing the bare literal constant `K` as the RHS operand, emitting `add.s dst, reg, fsK`
//! even when the source writes `K + expr`. Wrapping `K` in `(0, K)` prevents `cfe` from
//! treating the LHS as a bare literal constant so it preserves `add.s dst, fsK, reg`, while
//! `uopt` still hoists `K` into the same callee-saved float register with zero extra stack
//! space (unlike staging `expr` in a temporary `f32` local, which costs a 4-byte stack slot
//! under IDO 5.3). Measured 5 -> 0 on `func_802D9870` (`aero-fighters-assaul`).
use super::integer_repair_support::{edit, view};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "float_const_comma_lhs",
    families: &["float_const_comma_lhs"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "float_const_comma_lhs";
const LIMIT: usize = 12;

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Check if `slice` (trimmed) is a plain C float literal like `3.0f`, `0.5f`, `.5f`, `1e-2f`.
fn is_float_literal(slice: &[char]) -> bool {
    let mut s = slice;
    while let Some(&first) = s.first() {
        if first.is_ascii_whitespace() {
            s = &s[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = s.last() {
        if last.is_ascii_whitespace() {
            s = &s[..s.len() - 1];
        } else {
            break;
        }
    }
    if s.len() < 2 {
        return false;
    }
    let last = *s.last().unwrap();
    let has_f_suffix = last == 'f' || last == 'F';
    let body = if has_f_suffix { &s[..s.len() - 1] } else { s };
    if body.is_empty() {
        return false;
    }
    let mut saw_digit = false;
    let mut saw_dot = false;
    let mut saw_exp = false;
    let mut i = 0;
    while i < body.len() {
        let c = body[i];
        if c.is_ascii_digit() {
            saw_digit = true;
        } else if c == '.' && !saw_dot && !saw_exp {
            saw_dot = true;
        } else if (c == 'e' || c == 'E') && saw_digit && !saw_exp {
            saw_exp = true;
            if i + 1 < body.len() && (body[i + 1] == '+' || body[i + 1] == '-') {
                i += 1;
            }
            if i + 1 >= body.len() || !body[i + 1].is_ascii_digit() {
                return false;
            }
        } else {
            return false;
        }
        i += 1;
    }
    saw_digit && (saw_dot || saw_exp)
}

/// Strip matching outer parentheses from a slice, returning the inner slice.
fn strip_outer_parens(mut s: &[char]) -> &[char] {
    loop {
        while let Some(&c) = s.first() {
            if c.is_ascii_whitespace() {
                s = &s[1..];
            } else {
                break;
            }
        }
        while let Some(&c) = s.last() {
            if c.is_ascii_whitespace() {
                s = &s[..s.len() - 1];
            } else {
                break;
            }
        }
        if s.len() >= 2 && s[0] == '(' && s[s.len() - 1] == ')' {
            let mut depth = 0i32;
            let mut wraps_all = true;
            for (idx, &c) in s.iter().enumerate() {
                if c == '(' {
                    depth += 1;
                } else if c == ')' {
                    depth -= 1;
                    if depth == 0 && idx + 1 < s.len() {
                        wraps_all = false;
                        break;
                    }
                }
            }
            if wraps_all && depth == 0 {
                s = &s[1..s.len() - 1];
                continue;
            }
        }
        return s;
    }
}

/// Scan left from `op_pos` (an index in `clean`) for the immediately preceding operand of `op`.
/// Returns `(start, end)` in `clean` coordinates, trimmed of whitespace.
fn scan_lhs(clean: &[char], op_pos: usize, op: char) -> Option<(usize, usize)> {
    let mut end = op_pos;
    while end > 0 && clean[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end == 0 {
        return None;
    }
    let mut i = end;
    let mut depth = 0i32;
    while i > 0 {
        let c = clean[i - 1];
        if c == ')' || c == ']' {
            depth += 1;
            i -= 1;
            continue;
        }
        if c == '(' || c == '[' {
            if depth == 0 {
                break;
            }
            depth -= 1;
            i -= 1;
            continue;
        }
        if depth == 0 {
            let stop = match c {
                ',' | ';' | '{' | '}' | '=' | '?' | ':' | '|' | '&' | '^' | '<' | '>' | '!' => true,
                '+' | '-' => {
                    // Do not stop inside an exponent like `1.0e-3f`.
                    let in_exp = i >= 2
                        && (clean[i - 2] == 'e' || clean[i - 2] == 'E')
                        && i < end
                        && clean[i].is_ascii_digit();
                    !in_exp
                }
                '*' | '/' | '%' => op == '*',
                _ => false,
            };
            if stop {
                break;
            }
        }
        i -= 1;
    }
    if depth != 0 {
        return None;
    }
    while i < end && clean[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= end {
        return None;
    }
    // Skip `return ` keyword if it sits at the start of the scanned span.
    let ret_kw: [char; 6] = ['r', 'e', 't', 'u', 'r', 'n'];
    if end - i > 6
        && clean[i..i + 6] == ret_kw
        && clean[i + 6].is_ascii_whitespace()
    {
        i += 6;
        while i < end && clean[i].is_ascii_whitespace() {
            i += 1;
        }
    }
    if i >= end {
        return None;
    }
    Some((i, end))
}

/// Scan right from `op_pos + 1` for the immediately following operand of `op`.
fn scan_rhs(clean: &[char], op_pos: usize, body_end: usize, op: char) -> Option<(usize, usize)> {
    let mut start = op_pos + 1;
    while start < body_end && clean[start].is_ascii_whitespace() {
        start += 1;
    }
    if start >= body_end {
        return None;
    }
    let mut i = start;
    let mut depth = 0i32;
    while i < body_end {
        let c = clean[i];
        if c == '(' || c == '[' {
            depth += 1;
            i += 1;
            continue;
        }
        if c == ')' || c == ']' {
            if depth == 0 {
                break;
            }
            depth -= 1;
            i += 1;
            continue;
        }
        if depth == 0 {
            let stop = match c {
                ',' | ';' | '{' | '}' | '=' | '?' | ':' | '|' | '&' | '^' | '<' | '>' | '!' => true,
                '+' | '-' => {
                    let in_exp = i > start
                        && (clean[i - 1] == 'e' || clean[i - 1] == 'E')
                        && i + 1 < body_end
                        && clean[i + 1].is_ascii_digit();
                    // Allow leading unary +/- at start of RHS.
                    !in_exp && i > start
                }
                '*' | '/' | '%' => op == '*',
                _ => false,
            };
            if stop {
                break;
            }
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    while i > start && clean[i - 1].is_ascii_whitespace() {
        i -= 1;
    }
    if i <= start {
        return None;
    }
    Some((start, i))
}

fn is_binary_op(clean: &[char], pos: usize, op: char) -> bool {
    if clean[pos] != op {
        return false;
    }
    if pos + 1 < clean.len() {
        let next = clean[pos + 1];
        if next == '=' || (op == '+' && next == '+') {
            return false;
        }
    }
    if pos > 0 {
        let prev = clean[pos - 1];
        if op == '+' && prev == '+' {
            return false;
        }
        // Skip exponent sign `1.0e+3f`.
        if op == '+' && (prev == 'e' || prev == 'E') && pos + 1 < clean.len() && clean[pos + 1].is_ascii_digit() {
            return false;
        }
    }
    // Check that previous non-whitespace token can end an expression.
    let mut p = pos;
    while p > 0 && clean[p - 1].is_ascii_whitespace() {
        p -= 1;
    }
    if p == 0 {
        return false;
    }
    let prev = clean[p - 1];
    is_ident_char(prev) || prev == ')' || prev == ']' || prev == '.'
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body_start = part.opening + 1;
    let body_end = part.end.saturating_sub(1);

    let mut out = vec![];
    let mut seen: HashSet<Vec<char>> = HashSet::new();

    for &op in &['+', '*'] {
        for pos in body_start..body_end {
            if out.len() >= LIMIT {
                break;
            }
            if !is_binary_op(clean, pos, op) {
                continue;
            }
            let Some((ls, le)) = scan_lhs(clean, pos, op) else {
                continue;
            };
            let Some((rs, re)) = scan_rhs(clean, pos, body_end, op) else {
                continue;
            };
            let lhs_inner = strip_outer_parens(&clean[ls..le]);
            let rhs_inner = strip_outer_parens(&clean[rs..re]);
            let lhs_is_lit = is_float_literal(lhs_inner);
            let rhs_is_lit = is_float_literal(rhs_inner);
            let cand = if lhs_is_lit && !rhs_is_lit {
                let lit: String = lhs_inner.iter().collect();
                let repl = cs(&format!("(0, {lit})"));
                edit(source, &[(ls, le, repl)])
            } else if rhs_is_lit && !lhs_is_lit {
                let lit: String = rhs_inner.iter().collect();
                let lhs_text: String = source[ls..le].iter().collect();
                let repl = cs(&format!("(0, {lit}) {op} {lhs_text}"));
                edit(source, &[(ls, re, repl)])
            } else {
                continue;
            };
            if cand != source && seen.insert(cand.clone()) {
                out.push((cs(FAMILY), cand));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_const_comma_lhs.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_string(v: &[char]) -> String {
        v.iter().collect()
    }

    #[test]
    fn wraps_lhs_float_literal_in_zero_comma() {
        let src = cs(
            "void func_802D9870(s32 var_s2) {\n\
    func_802C57CC(0, 3.0f + (((f32) var_s2) * 3.0f));\n\
}\n",
        );
        let res = variants(&src, &cs("func_802D9870"));
        assert!(res.iter().any(|(f, t)| {
            to_string(f) == FAMILY
                && to_string(t).contains("(0, 3.0f) + (((f32) var_s2) * 3.0f)")
        }));
    }

    #[test]
    fn swaps_rhs_float_literal_to_comma_lhs() {
        let src = cs(
            "void func_test(s32 i) {\n\
    f32 x = (((f32) i) * 3.0f) + 3.0f;\n\
}\n",
        );
        let res = variants(&src, &cs("func_test"));
        assert!(res.iter().any(|(_, t)| {
            to_string(t).contains("(0, 3.0f) + (((f32) i) * 3.0f)")
        }));
    }

    #[test]
    fn skips_already_wrapped_literal() {
        let src = cs(
            "void func_test(s32 i) {\n\
    f32 x = (0, 3.0f) + ((f32) i);\n\
}\n",
        );
        let res = variants(&src, &cs("func_test"));
        assert!(res.is_empty());
    }
}
