//! guarded_compare_return_branch: a guarded compare returned as a value (`if (g) { return x == K; } return 0;`),
//! written as a branch that returns the constants (`if (g && x == K) { return 1; } return 0;`, or the compare
//! nested inside the guard).
//!
//! An N64 game's SN GCC 2.7.2 `-O1` leaf (`if (p != NULL) { return *p == 4; } return 0;`, `p` a volatile global
//! read twice) stalled at 15: every value-returning spelling (the `if`, `?:`, `&&`, a result local) put the
//! guard's pointer in `$v0` and so the target's `$v1` pointer never appeared. Hypothesis, from the `-da` dumps:
//! written as `return x == K;` the compare is a pseudo local to its block, and local-alloc hands the guard's
//! pointer `$v0` before global-alloc sees the result; written as `if (...) return 1; return 0;`, jump.c's
//! store-flag pass turns the two constant returns into the same `xori; sltiu` but the 0 is now the return
//! register set before the branch (`move $v0,$zero` in the delay slot), so the pointer avoids `$v0`. Both
//! spellings below matched exactly; the value-return form nested in the guard (`return 0;` inside it) did not
//! (210), so the shared tail `return 0;` is kept as the only one.

use super::pattern_repairs::{finditer, group, re_m};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "guarded_compare_return_branch";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_compare_return_branch",
    families: &["guarded_compare_return_branch"],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// The index of a top-level relational operator in `e`, or `None` when `e` is not one compare (a `&&`, `||`, `?:`
/// or a comma at the top level, or no compare at all).
fn top_compare(e: &[char]) -> Option<usize> {
    let mut depth = 0i32;
    let mut found = None;
    let mut i = 0;
    while i < e.len() {
        let c = e[i];
        let next = e.get(i + 1).copied();
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 => {}
            '?' | ',' => return None,
            '&' if next == Some('&') => return None,
            '|' if next == Some('|') => return None,
            '=' | '!' if next == Some('=') => {
                found = found.or(Some(i));
                i += 1;
            }
            '>' if i > 0 && e[i - 1] == '-' => {} // `->`
            '<' | '>' => {
                if next == Some(c) {
                    // a shift, not a compare
                    i += 1;
                } else {
                    found = found.or(Some(i));
                }
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// `(x == K)` without the parentheses that only belong to the `return`.
fn strip_outer(e: &str) -> String {
    let c: Vec<char> = e.chars().collect();
    if c.len() < 2 || c[0] != '(' || c[c.len() - 1] != ')' {
        return e.to_string();
    }
    let mut depth = 0i32;
    for (i, &ch) in c.iter().enumerate() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 && i != c.len() - 1 {
                    return e.to_string(); // `(a) == (b)`
                }
            }
            _ => {}
        }
    }
    strip_outer(c[1..c.len() - 1].iter().collect::<String>().trim())
}

fn needs_parens(g: &str) -> bool {
    g.contains("||") || g.contains('?') || g.contains(',')
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let pat = re_m(
        r"^([ \t]*)if\s*\(([^{};\n]+)\)\s*\{\s*return\s+([^;{}\n]+);\s*\}\s*\n[ \t]*return\s+(0|FALSE|false)\s*;",
    );
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for m in finditer(&pat, source, 0, source.len()) {
        let (Some(start), Some(end)) = (m[0], m[1]) else { continue };
        let indent: String = group(source, &m, 1).iter().collect();
        let guard: String = group(source, &m, 2).iter().collect::<String>().trim().to_string();
        let value = group(source, &m, 3);
        let zero: String = group(source, &m, 4).iter().collect();
        let cmp = strip_outer(value.iter().collect::<String>().trim());
        if top_compare(&cmp.chars().collect::<Vec<_>>()).is_none() {
            continue;
        }
        let one = if zero == "0" { "1" } else if zero == "FALSE" { "TRUE" } else { "true" };
        let g = if needs_parens(&guard) { format!("({guard})") } else { guard.clone() };
        let joined = format!(
            "{indent}if ({g} && {cmp}) {{\n{indent}    return {one};\n{indent}}}\n{indent}return {zero};"
        );
        let nested = format!(
            "{indent}if ({guard}) {{\n{indent}    if ({cmp}) {{\n{indent}        return {one};\n{indent}    }}\n{indent}}}\n{indent}return {zero};"
        );
        for replacement in [joined, nested] {
            let mut candidate = Vec::with_capacity(source.len() + 48);
            candidate.extend_from_slice(&source[..start]);
            candidate.extend(replacement.chars());
            candidate.extend_from_slice(&source[end..]);
            if candidate != source && !out.iter().any(|(_, t)| *t == candidate) {
                out.push((cs(FAMILY), candidate));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_compare_return_branch.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEAF: &str = "extern u8 * volatile D_80257B10;

s32 func_80237884(void)
{
    if (D_80257B10 != NULL) {
        return *D_80257B10 == 4;
    }
    return 0;
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func_80237884")).into_iter().map(|(f, t)| {
            assert_eq!(f, cs(FAMILY));
            t.iter().collect()
        }).collect()
    }

    #[test]
    fn writes_the_guarded_compare_as_constant_returns() {
        let out = texts(LEAF);
        assert_eq!(out.len(), 2);
        // Both spellings matched the SN GCC 2.7.2 -O1 leaf exactly.
        assert!(out[0].contains("    if (D_80257B10 != NULL && *D_80257B10 == 4) {\n        return 1;\n    }\n    return 0;\n}"));
        assert!(out[1].contains(
            "    if (D_80257B10 != NULL) {\n        if (*D_80257B10 == 4) {\n            return 1;\n        }\n    }\n    return 0;\n}"
        ));
        assert!(!out[0].contains("return *D_80257B10"));
    }

    #[test]
    fn parenthesises_an_or_guard_and_strips_return_parens() {
        let out = texts("s32 f(s32 a, s32 b)\n{\n    if (a == 1 || b) {\n        return (a < 3);\n    }\n    return FALSE;\n}\n");
        assert!(out[0].contains("if ((a == 1 || b) && a < 3) {\n        return TRUE;\n    }\n    return FALSE;"));
    }

    #[test]
    fn leaves_non_compare_values_and_other_tails_alone() {
        assert!(texts("s32 f(s32 *p)\n{\n    if (p != NULL) {\n        return *p;\n    }\n    return 0;\n}\n").is_empty());
        assert!(texts("s32 f(S *p)\n{\n    if (p) {\n        return p->x;\n    }\n    return 0;\n}\n").is_empty());
        assert!(texts("s32 f(s32 a)\n{\n    if (a) {\n        return a << 2;\n    }\n    return 0;\n}\n").is_empty());
        assert!(texts("s32 f(s32 a, s32 b)\n{\n    if (a) {\n        return a == 1 && b;\n    }\n    return 0;\n}\n").is_empty());
        assert!(texts("s32 f(s32 a)\n{\n    if (a) {\n        return a == 1;\n    }\n    return 5;\n}\n").is_empty());
    }
}
