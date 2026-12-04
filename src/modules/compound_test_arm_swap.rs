//! Rust-only repair: an `if (x != K || y) { rest } else { T; return; }` written as `if ((x == K) && !y) { T; return; }
//! else { rest }`: the compound test negated by De Morgan and the two arms swapped.
//!
//! A test with `||` or `&&` becomes a chain of branches, one per operand, and which arm they jump over decides the
//! layout: the short exit written first branches to `else` only when the whole test holds, the long body written first
//! is skipped by each operand failing in turn. m2c prints the test the way the body wants it (the long arm under the
//! `||`), the game wrote the early exit under the `&&`. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1) swapping
//! one such arm pair took the judge from 6020 to 5125 (its step 4 of four, each found by hand). `else_if_arm_swap` does
//! the same for a test that is one comparison.
//!
//! Offered for a braced `if`/`else` (plain `else`, in an `else if` chain or not) whose test joins operands with `||`
//! only or with `&&` only (an operand may be a parenthesised group of the same kind) and whose `else` arm always leaves
//! and is shorter than the `if` arm. Each operand is negated where it stands (`==`/`!=`, `<`/`>=`, `>`/`<=`, `!x`/`x`,
//! otherwise `!` is put in front), the joiner turns into the other one, and the arms trade places.
use super::arm_flow_kit::{block_exits, keyword_at, matching, skip_ws};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "compound_test_arm_swap",
    families: &["compound_test_arm_swap"],
    needs: &["source", "name"],
    order: 99,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "compound_test_arm_swap";
const LIMIT: usize = 24;

/// The positions of the depth-0 `||` and `&&` joiners in `t` (each as the index of its first character).
fn joiners(t: &[char]) -> Option<(Vec<usize>, char)> {
    let (mut depth, mut at, mut kind) = (0i64, vec![], None);
    let mut i = 0;
    while i < t.len() {
        match t[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '|' | '&' if depth == 0 && t.get(i + 1) == Some(&t[i]) => {
                match kind {
                    None => kind = Some(t[i]),
                    Some(k) if k != t[i] => return None,
                    _ => {}
                }
                at.push(i);
                i += 1;
            }
            '?' | ',' if depth == 0 => return None,
            _ => {}
        }
        i += 1;
    }
    kind.map(|k| (at, k))
}

/// Whether the whole of `t` is one parenthesised group.
fn wrapped(t: &[char]) -> bool {
    t.first() == Some(&'(') && matching(t, 0) == Some(t.len() - 1)
}

fn negate_atom(t: &[char]) -> Option<String> {
    let s: String = t.iter().collect();
    let s = s.trim();
    let c: Vec<char> = s.chars().collect();
    if c.is_empty() || s.contains('=') && !s.contains("==") && !s.contains("!=") && !s.contains("<=") && !s.contains(">=") {
        return None;
    }
    // a single depth-0 comparison
    let (mut depth, mut found) = (0i64, vec![]);
    let mut i = 0;
    while i < c.len() {
        match c[i] {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '=' | '!' | '<' | '>' if depth == 0 => {
                let next = c.get(i + 1).copied();
                let prev = if i > 0 { c[i - 1] } else { ' ' };
                if c[i] == '!' && next != Some('=') {
                    // unary not
                } else if c[i] == '<' && (next == Some('<') || prev == '<') || c[i] == '>' && (next == Some('>') || prev == '>' || prev == '-') {
                    // a shift, or `->`
                } else if c[i] == '=' && (prev == '=' || prev == '!' || prev == '<' || prev == '>') {
                    // second character of an operator already taken
                } else {
                    let two = next == Some('=');
                    let len = if two { 2 } else { 1 };
                    found.push((i, len));
                    i += len - 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    match found.len() {
        1 => {
            let (p, len) = found[0];
            let op: String = c[p..p + len].iter().collect();
            let flipped = match op.as_str() {
                "==" => "!=",
                "!=" => "==",
                "<" => ">=",
                ">=" => "<",
                ">" => "<=",
                "<=" => ">",
                _ => return None,
            };
            let left: String = c[..p].iter().collect();
            let right: String = c[p + len..].iter().collect();
            Some(format!("{}{}{}", left.trim_end(), format!(" {flipped} "), right.trim_start()))
        }
        0 => {
            if let Some(rest) = s.strip_prefix('!') {
                let rest = rest.trim();
                let r: Vec<char> = rest.chars().collect();
                if r.is_empty() || (!wrapped(&r) && r.iter().any(|ch| matches!(ch, '&' | '|' | '+' | '-' | '*' | '/' | '%' | '^' | '~' | '!')) && !rest.contains("->")) {
                    return None;
                }
                return Some(rest.to_string());
            }
            let plain = c.iter().all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '.'));
            Some(if plain || wrapped(&c) || c.last() == Some(&')') && !c.iter().any(|ch| matches!(ch, '&' | '|' | '+' | '*' | '/' | '%' | '^' | '<' | '>')) {
                format!("!{s}")
            } else {
                format!("!({s})")
            })
        }
        _ => None,
    }
}

/// `t` negated: operands negated where they stand, `||` and `&&` exchanged. `None` when it is not one joined list.
fn negate_list(t: &[char]) -> Option<String> {
    let (at, kind) = joiners(t)?;
    let mut parts = vec![];
    let mut from = 0;
    for &p in &at {
        parts.push(&t[from..p]);
        from = p + 2;
    }
    parts.push(&t[from..]);
    let mut out = vec![];
    for part in parts {
        let s: String = part.iter().collect();
        let c: Vec<char> = s.trim().chars().collect();
        out.push(if wrapped(&c) {
            let inner = &c[1..c.len() - 1];
            match negate_list(inner) {
                Some(n) => format!("({n})"),
                None => format!("({})", negate_atom(inner)?),
            }
        } else {
            negate_atom(&c)?
        });
    }
    Some(out.join(if kind == '|' { " && " } else { " || " }))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let hi = part.end.saturating_sub(1);
    let mut out = vec![];
    for m in finditer(&re(r"(?<![\w.])if\s*\("), clean, part.opening + 1, hi) {
        let (fs, fe) = (m[0].unwrap(), m[1].unwrap());
        let Some(cond_close) = matching(clean, fe - 1) else { continue };
        let cond = &source[fe..cond_close];
        if cond.contains(&'"') {
            continue;
        }
        let a_open = skip_ws(clean, cond_close + 1);
        if clean.get(a_open) != Some(&'{') {
            continue;
        }
        let Some(a_close) = matching(clean, a_open) else { continue };
        let e = skip_ws(clean, a_close + 1);
        if !keyword_at(clean, e, "else") {
            continue;
        }
        let b_open = skip_ws(clean, e + 4);
        if clean.get(b_open) != Some(&'{') {
            continue;
        }
        let Some(b_close) = matching(clean, b_open) else { continue };
        if !block_exits(clean, b_open + 1, b_close) || b_close - b_open >= a_close - a_open {
            continue;
        }
        let Some(negated) = negate_list(cond) else { continue };
        let edits: Vec<Edit> = vec![
            (fe, cond_close, cs(&negated)),
            (a_open + 1, a_close, source[b_open + 1..b_close].to_vec()),
            (b_open + 1, b_close, source[a_open + 1..a_close].to_vec()),
        ];
        let _ = fs;
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compound_test_arm_swap.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    fn neg(t: &str) -> Option<String> {
        negate_list(&t.chars().collect::<Vec<_>>())
    }

    #[test]
    fn negates_each_operand_and_exchanges_the_joiner() {
        assert_eq!(neg("(a != 1) || (b != 0)").unwrap(), "(a == 1) && (b == 0)");
        assert_eq!(neg("a != 1 || b").unwrap(), "a == 1 && !b");
        assert_eq!(neg("!a && (b < 3 || c)").unwrap(), "a || (b >= 3 && !c)");
        assert_eq!(neg("x >= 2 && (y & 4)").unwrap(), "x < 2 || (!(y & 4))");
        assert!(neg("a < b").is_none());
        assert!(neg("a || b && c").is_none());
        assert!(neg("(x = 3) || b").is_none());
    }

    #[test]
    fn swaps_a_long_arm_with_the_early_exit() {
        let source = "void f(void) {\n    if (q) {\n        z = 0;\n    } else if ((s != 1) || (d != 0)) {\n        a = 1;\n        b = 2;\n        c = 3;\n    } else {\n        t = 2;\n        return;\n    }\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void) {\n    if (q) {\n        z = 0;\n    } else if ((s == 1) && (d == 0)) {\n        t = 2;\n        return;\n    } else {\n        a = 1;\n        b = 2;\n        c = 3;\n    }\n}\n"
        );
    }

    #[test]
    fn leaves_an_else_that_falls_through_and_a_single_comparison() {
        assert!(texts("void f(void) {\n    if ((s != 1) || d) {\n        a = 1;\n        b = 2;\n    } else {\n        t = 2;\n    }\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (s != 1) {\n        a = 1;\n        b = 2;\n    } else {\n        return;\n    }\n}\n").is_empty());
    }
}
