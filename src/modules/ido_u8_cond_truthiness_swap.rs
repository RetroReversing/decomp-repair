//! Rust-only repair for IDO 7.1 `-O2` `u8` parameter CSE/spill avoidance in compound `&&`
//! conditions and follow-up `== 0` tests.
//!
//! Under IDO 7.1 `-O2`, when a narrow integer parameter (`u8` / `s8`) is tested with an explicit
//! `!= 0` comparison in a compound `&&` condition and tested again later (e.g. `if (arg1 == 0)`),
//! `uopt` CSEs the promoted `u8 -> s32` load across intermediate calls and spills it to a new
//! stack slot (`sw $t8, 0x34($sp)`), inflating the frame by 8 bytes. Writing bare truthiness
//! (`if (arg1 && (...))`) or logical negation (`if (!arg1)`) emits a different frontend tree so
//! IDO reloads `lbu` directly from the parameter's home slot without a spill slot.
//!
//! When an earlier saved best has the `&&` operands reversed (`if ((sp47 != 0xFF) && (arg1 != 0))`)
//! because swapping alone regresses (285 -> 517 due to the CSE spill), combining the `&&` operand
//! swap with bare truthiness (`if (arg1 && (sp47 != 0xFF))`) reaches 0 in one step.
//!
//! Case: `aero-fighters-assaul` `func_803207A4` (IDO 7.1 `-O2`, 80 insns):
//! - Saved best `if ((sp47 != 0xFF) && (arg1 != 0))` (score 285) -> `if (arg1 && (sp47 != 0xFF))`
//!   (score 0, byte-identical).
//! - Swapped `if ((arg1 != 0) && (sp47 != 0xFF))` (score 517) -> `if (arg1 && (sp47 != 0xFF))`
//!   or `if (!arg1)` (score 0, byte-identical).

use super::aero_text::{match_close, text};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};
use std::collections::HashSet;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "ido_u8_cond_truthiness_swap",
    families: &["ido_u8_cond_truthiness_swap"],
    needs: &["source", "name"],
    order: 88,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "ido_u8_cond_truthiness_swap";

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

fn find_narrow_params(src: &[char], opening: usize) -> Vec<String> {
    let close_paren = match src[..opening].iter().rposition(|&c| c == ')') {
        Some(p) => p,
        None => return vec![],
    };
    let mut depth = 0i32;
    let mut open_paren = None;
    for i in (0..=close_paren).rev() {
        match src[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    open_paren = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(op) = open_paren else {
        return vec![];
    };
    let params = text(src, op + 1, close_paren);
    let param_re =
        re(r"^(?:const\s+)?(?:u8|s8|unsigned\s+char|signed\s+char)\s+([A-Za-z_][A-Za-z0-9_]*)$");
    let mut out = Vec::new();
    for piece in params.split(',') {
        let p = piece.trim();
        let pc = cs(p);
        if let Some(m) = param_re.match_at(&pc, 0) {
            out.push(text(&pc, m[2].unwrap(), m[3].unwrap()));
        }
    }
    out
}

/// Split `cond` at a single top-level `&&` (not inside parentheses, and with no top-level `||`).
fn split_single_top_and(cond: &str) -> Option<(&str, &str)> {
    let bytes = cond.as_bytes();
    let mut depth = 0i32;
    let mut found: Option<usize> = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            _ if depth == 0 && i + 1 < bytes.len() => {
                let pair = &bytes[i..i + 2];
                if pair == b"||" {
                    return None;
                }
                if pair == b"&&" {
                    if found.is_some() {
                        return None;
                    }
                    found = Some(i);
                    i += 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    if depth != 0 {
        return None;
    }
    let pos = found?;
    Some((cond[..pos].trim(), cond[pos + 2..].trim()))
}

fn is_param_cmp_zero(expr: &str, param: &str, op: &str) -> bool {
    let s = strip_outer_parens(expr);
    let Some(rest) = s.strip_prefix(param) else {
        return false;
    };
    // Ensure word boundary after `param`.
    if rest
        .chars()
        .next()
        .map(|c| c.is_ascii_alphanumeric() || c == '_')
        .unwrap_or(false)
    {
        return false;
    }
    let rest = rest.trim_start();
    let Some(rhs) = rest.strip_prefix(op) else {
        return false;
    };
    let rhs = rhs.trim();
    rhs == "0" || rhs == "0U" || rhs == "0u"
}

fn ensure_grouped(expr: &str) -> String {
    let t = expr.trim();
    if t.starts_with('(') && t.ends_with(')') && balanced_parens(&t[1..t.len() - 1]) {
        t.to_string()
    } else {
        format!("({t})")
    }
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let params = find_narrow_params(source, part.opening);
    if params.is_empty() {
        return vec![];
    }

    let clean = &part.clean;
    let active_params: Vec<String> = params
        .into_iter()
        .filter(|p| {
            finditer(&re(&format!(r"\b{p}\b")), clean, part.opening, part.end).len() >= 2
        })
        .collect();
    if active_params.is_empty() {
        return vec![];
    }

    let mut out = Vec::new();
    let mut seen = HashSet::new();
    seen.insert(source.to_vec());
    let mut push = |cand: Vec<char>| {
        if seen.insert(cand.clone()) {
            out.push((cs(FAMILY), cand));
        }
    };

    let if_re = re(r"\bif\s*\(");
    for m in finditer(&if_re, clean, part.opening, part.end) {
        let open_paren = m[1].unwrap() - 1;
        let Some(close_paren) = match_close(clean, open_paren) else {
            continue;
        };
        if close_paren >= part.end {
            continue;
        }
        let cond_start = open_paren + 1;
        let cond_end = close_paren;
        let cond_raw = text(clean, cond_start, cond_end);
        let cond_trimmed = cond_raw.trim();

        for p in &active_params {
            if let Some((lhs, rhs)) = split_single_top_and(cond_trimmed) {
                if is_param_cmp_zero(rhs, p, "!=") {
                    let other = ensure_grouped(lhs);
                    // Combined swap + bare truthiness: `if ((A) && (p != 0))` -> `if (p && (A))`
                    push(edit(
                        source,
                        &[(cond_start, cond_end, cs(&format!("{p} && {other}")))],
                    ));
                    // In-place bare truthiness: `if ((A) && (p != 0))` -> `if ((A) && p)`
                    push(edit(
                        source,
                        &[(cond_start, cond_end, cs(&format!("{other} && {p}")))],
                    ));
                } else if is_param_cmp_zero(lhs, p, "!=") {
                    let other = ensure_grouped(rhs);
                    // Bare truthiness: `if ((p != 0) && (B))` -> `if (p && (B))`
                    push(edit(
                        source,
                        &[(cond_start, cond_end, cs(&format!("{p} && {other}")))],
                    ));
                }
            } else if is_param_cmp_zero(cond_trimmed, p, "==") {
                // Negated truthiness: `if (p == 0)` -> `if (!p)`
                push(edit(
                    source,
                    &[(cond_start, cond_end, cs(&format!("!{p}")))],
                ));
            }
        }
    }

    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "ido_u8_cond_truthiness_swap.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_str(c: &[char]) -> String {
        c.iter().collect()
    }

    #[test]
    fn swaps_and_drops_ne_zero_for_u8_param() {
        let src = cs(r#"void f(u8 *arg0, u8 arg1) {
    u8 sp47 = arg0[0];
    if ((sp47 != 0xFF) && (arg1 != 0)) {
        bar(arg0);
    }
    if (arg1 == 0) {
        baz(arg0);
    }
}
"#);
        let res = variants(&src, &cs("f"));
        assert!(
            res.iter()
                .any(|(_, c)| to_str(c).contains("if (arg1 && (sp47 != 0xFF))")),
            "expected swapped bare-truthiness child"
        );
        assert!(
            res.iter()
                .any(|(_, c)| to_str(c).contains("if (!arg1)")),
            "expected negated-truthiness child"
        );
    }

    #[test]
    fn drops_ne_zero_when_u8_param_is_first() {
        let src = cs(r#"void f(u8 *arg0, u8 arg1) {
    u8 sp47 = arg0[0];
    if ((arg1 != 0) && (sp47 != 0xFF)) {
        bar(arg0);
    }
    if (arg1 == 0) {
        baz(arg0);
    }
}
"#);
        let res = variants(&src, &cs("f"));
        assert!(
            res.iter()
                .any(|(_, c)| to_str(c).contains("if (arg1 && (sp47 != 0xFF))")),
            "expected bare-truthiness child"
        );
    }

    #[test]
    fn ignores_single_use_or_non_narrow_param() {
        let src1 = cs("void f(u8 *arg0, s32 arg1) {\n    if ((arg0[0] != 0) && (arg1 != 0)) { bar(); }\n    if (arg1 == 0) { baz(); }\n}\n");
        assert!(variants(&src1, &cs("f")).is_empty());

        let src2 = cs("void f(u8 *arg0, u8 arg1) {\n    if ((arg0[0] != 0) && (arg1 != 0)) { bar(); }\n}\n");
        assert!(variants(&src2, &cs("f")).is_empty());
    }
}
