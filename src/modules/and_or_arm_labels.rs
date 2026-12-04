//! and_or_arm_labels: `if (A && (B || C)) { T } else { E }` written as nested `if`s that jump into each other's arms,
//! with a dead back edge to the inner test:
//!
//! ```text
//! if (A && (B || C)) {           if (A) {
//!     T;                             if (B) {
//! } else {                               goto or_body;
//!     E;                 ->          }
//! }                              or_test:
//!                                    if (C) {
//!                                    or_body:
//!                                        T;
//!                                    } else {
//!                                    or_else:
//!                                        E;
//!                                    }
//!                                    do { or_once = 0; } while (0);
//!                                    if (or_once) goto or_test;
//!                                } else {
//!                                    goto or_else;
//!                                }
//! ```
//!
//! The program is the same (`or_once` is zero, so the back edge never runs). The source had the `||` arm as its own
//! `if` that the first test jumps into: GCC then lays the `C` test out after `B`'s jump with the else arm reached from
//! both failed tests, where one `&&`/`||` condition gives jump.c's own order. The label before `C` with a dead back
//! edge is the cse boundary `dead_backedge_label` documents (cse.c ends an extended basic block at a label that still
//! has a jump; the rerun folds the goto away), so `C`'s read of a field `A` already compared is loaded again as in the
//! target. A 2011-instruction N64 player update (SN GCC 2.8.1, `-G0 -mips3 -O2 ... -mfp32`) went 1275 -> 1090 with it,
//! on a hit test comparing one field twice (`(k != 0x1C2 || ...) && ((... ) || k == 0x1F4)`). Offered with and without
//! the back edge, for each such `if` with an `else` arm. Proposals; the byte judge decides.
use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "and_or_arm_labels";
const LIMIT: usize = 12;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 179,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// `s` without one pair of parentheses enclosing all of it.
fn unwrap(s: &str) -> &str {
    let s = s.trim();
    if !(s.starts_with('(') && s.ends_with(')')) {
        return s;
    }
    let mut depth = 0;
    for (k, c) in s.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && k + 1 != s.len() {
                    return s;
                }
            }
            _ => {}
        }
    }
    s[1..s.len() - 1].trim()
}

/// The first top-level `op` splits `s` in two.
fn split_top<'a>(s: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let b = s.as_bytes();
    let mut depth = 0i32;
    let mut k = 0;
    while k < b.len() {
        match b[k] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ if depth == 0 && s[k..].starts_with(op) => return Some((s[..k].trim(), s[k + op.len()..].trim())),
            _ => {}
        }
        k += 1;
    }
    None
}

/// The closing line of the `{` that ends line `i`.
fn own_close(clean: &[&str], i: usize) -> Option<usize> {
    let mut depth = 0;
    for (k, l) in clean.iter().enumerate().skip(i) {
        // on line i, only from its last `{` (`} else {` closes the arm before it)
        let from = if k == i { l.rfind('{')? } else { 0 };
        for c in l[from..].chars() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(k);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() || lines.len() < 3 || body.contains("or_body_") || body.contains("or_once_") {
        return vec![];
    }
    let mut output = Vec::new();
    let mut n = 0;
    for (i, line) in clean.iter().enumerate() {
        let t = line.trim();
        let Some(cond) = t.strip_prefix("if (").and_then(|c| c.strip_suffix(") {")) else { continue };
        if t.starts_with("} else") || lines[i].trim() != t {
            continue;
        }
        let Some((a, rest)) = split_top(unwrap(cond), "&&") else { continue };
        let Some((b, c)) = split_top(unwrap(rest), "||") else { continue };
        if split_top(rest, "&&").is_some() && !rest.starts_with('(') {
            continue; // `A && B && C`: not an `||` second operand
        }
        let (a, b, c) = (unwrap(a), unwrap(b), unwrap(c));
        let Some(mid) = own_close(&clean, i) else { continue };
        if clean[mid].trim() != "} else {" {
            continue;
        }
        let Some(end) = own_close(&clean, mid) else { continue };
        if clean[end].trim() != "}" {
            continue;
        }
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let inner = format!("{indent}    ");
        let (body_l, test_l, else_l, flag) = (format!("or_body_{n}"), format!("or_test_{n}"), format!("or_else_{n}"), format!("or_once_{n}"));
        for back_edge in [true, false] {
            let mut out: Vec<String> = Vec::new();
            for (k, l) in lines.iter().enumerate() {
                if k == 1 && back_edge {
                    out.push(format!("    s32 {flag};"));
                }
                if k == i {
                    out.push(format!("{indent}if ({a}) {{"));
                    out.push(format!("{inner}if ({b}) {{"));
                    out.push(format!("{inner}    goto {body_l};"));
                    out.push(format!("{inner}}}"));
                    if back_edge {
                        out.push(format!("{inner}{test_l}:"));
                    }
                    out.push(format!("{inner}if ({c}) {{"));
                    out.push(format!("{inner}{body_l}:"));
                } else if k == mid {
                    out.push(format!("{inner}}} else {{"));
                    out.push(format!("{inner}{else_l}:"));
                } else if k == end {
                    out.push(format!("{inner}}}"));
                    if back_edge {
                        out.push(format!("{inner}do {{ {flag} = 0; }} while (0);"));
                        out.push(format!("{inner}if ({flag}) goto {test_l};"));
                    }
                    out.push(format!("{indent}}} else {{"));
                    out.push(format!("{inner}goto {else_l};"));
                    out.push(format!("{indent}}}"));
                } else if (i < k && k < end) && !l.trim().is_empty() {
                    out.push(format!("    {l}"));
                } else {
                    out.push(l.to_string());
                }
            }
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(out.join("\n").chars());
            child.extend(source[part.end - 1..].iter());
            output.push((cs(FAMILY), child));
        }
        n += 1;
        if output.len() >= LIMIT {
            break;
        }
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "and_or_arm_labels.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void f(S *p) {\n    if (p != NULL) {\n        if (((p->k != 1) || (p->t != 2)) && (((G == 1) && (H == 0)) || (p->k == 5))) {\n            p->a = 1;\n        } else {\n            p->b = 0;\n        }\n        g();\n    }\n}\n";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    #[test]
    fn nests_the_or_arm_with_labels_and_a_dead_back_edge() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 2, "{}", t.join("\n--\n"));
        let want = "void f(S *p) {\n    s32 or_once_0;\n    if (p != NULL) {\n        if ((p->k != 1) || (p->t != 2)) {\n            if ((G == 1) && (H == 0)) {\n                goto or_body_0;\n            }\n            or_test_0:\n            if (p->k == 5) {\n            or_body_0:\n                p->a = 1;\n            } else {\n            or_else_0:\n                p->b = 0;\n            }\n            do { or_once_0 = 0; } while (0);\n            if (or_once_0) goto or_test_0;\n        } else {\n            goto or_else_0;\n        }\n        g();\n    }\n}\n";
        assert_eq!(t[0], want);
        assert!(!t[1].contains("or_once_0") && t[1].contains("goto or_else_0;"), "{}", t[1]);
    }

    #[test]
    fn declines_without_else_or_without_or() {
        assert!(texts(&SOURCE.replace("        } else {\n            p->b = 0;\n        }\n", "        }\n")).is_empty());
        assert!(texts("void f(S *p) {\n    if ((p->k != 1) && (p->t == 2)) {\n        g();\n    } else {\n        h();\n    }\n}\n").is_empty());
    }
}
