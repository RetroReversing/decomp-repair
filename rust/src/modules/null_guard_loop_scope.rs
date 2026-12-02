//! null_guard_loop_scope: an early-return guard on a pointer that is tested again below it (`if (p == NULL && c)
//! return; ... if (p != NULL) {..}`), written as a `do { if (p != NULL) break; if (c) return; } while (0);` scope.
//!
//! SN GCC 2.8.1 (a 196-instruction N64 actor update): the target keeps the redundant second test (`beqz $s1` after
//! the guard's fall-through, the first `bnez` threaded past it into the hit block). In a plain `&&` guard or a nested
//! `if` cse proves `p == NULL` on the fall-through and turns the second test into a `j`; the loop notes of the
//! one-shot scope stop the first cse from following, and with `-fno-rerun-cse-after-loop` (that function's profile)
//! the test survives (320 -> 400 -> 0 with the profile). Also rewrites a search's
//! `while (p == NULL) { if (c) return; do { break; } while (0); }` scaffold into the same scope.
use super::pattern_repairs::{finditer, group, re};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "null_guard_loop_scope";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const RET: &str = r"(?:\{\s*return\s*;\s*\}|return\s*;)";

fn balanced(text: &str) -> bool {
    let mut depth = 0i32;
    for c in text.chars() {
        match c {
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

/// Whether `rest` tests `p` again (`if (p != NULL)`, `if (p)`).
fn retested(rest: &str, p: &str) -> bool {
    let probe = cs(rest);
    let rx = re(&format!(r"\bif\s*\(\s*{p}\s*(?:!=\s*NULL\s*|!=\s*0\s*)?\)"));
    !finditer(&rx, &probe, 0, probe.len()).is_empty()
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("NULL") && !src.contains("== 0") {
        return vec![];
    }
    let null = r"(?:NULL|0)";
    let patterns = [
        format!(r"if\s*\(\s*(\w+)\s*==\s*{null}\s*&&\s*([^;{{}}]+?)\)\s*{RET}"),
        format!(r"if\s*\(\s*!\s*(\w+)\s*&&\s*([^;{{}}]+?)\)\s*{RET}"),
        format!(r"if\s*\(\s*(\w+)\s*==\s*{null}\s*\)\s*\{{\s*if\s*\(([^;{{}}]+)\)\s*{RET}\s*\}}"),
        format!(
            r"while\s*\(\s*(\w+)\s*==\s*{null}\s*\)\s*\{{\s*if\s*\(([^;{{}}]+)\)\s*{RET}\s*(?:do\s*\{{\s*break\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;\s*|break\s*;\s*)?\}}"
        ),
    ];
    let mut out: Vec<(Vec<char>, Vec<char>)> = Vec::new();
    for pattern in patterns.iter() {
        let rx = re(pattern);
        for m in finditer(&rx, source, 0, source.len()) {
            let (start, end) = (m[0].unwrap(), m[1].unwrap());
            let p: String = group(source, &m, 1).iter().collect();
            let cond: String = group(source, &m, 2).iter().collect();
            let cond = cond.trim();
            if !balanced(cond) || cond.contains("||") || cond.contains('?') {
                continue;
            }
            let rest: String = source[end..].iter().collect();
            if !retested(&rest, &p) {
                continue;
            }
            let prefix: String = source[..start].iter().collect();
            let next = format!("{prefix}do {{ if ({p} != NULL) break; if ({cond}) return; }} while (0);{rest}");
            if next != src && !out.iter().any(|(_, t)| t.iter().collect::<String>() == next) {
                out.push((cs(FAMILY), cs(&next)));
            }
            if out.len() >= 4 {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "null_guard_loop_scope.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn scopes_a_conjunction_guard() {
        let out = one("void f(E *t) {\n  t = g();\n  if (t == NULL && gA->type != 0xFFFF)\n    return;\n  if (t != NULL) { t->u = 1; }\n  h();\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("do { if (t != NULL) break; if (gA->type != 0xFFFF) return; } while (0);"));
        assert!(out[0].contains("if (t != NULL) { t->u = 1; }"));
    }

    #[test]
    fn scopes_the_search_while_scaffold() {
        let out = one("void f(E *t) {\n  while (t == NULL)\n  {\n    if (gA->type != 0xFFFF)\n    {\n      return;\n    }\n do { break; } while (0);\n  }\n\n  if (t != NULL)\n  {\n    t->u = 1;\n  }\n}\n");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("do { if (t != NULL) break; if (gA->type != 0xFFFF) return; } while (0);"));
        assert!(!out[0].contains("while (t == NULL)"));
    }

    #[test]
    fn needs_a_second_test() {
        assert!(one("void f(E *t) {\n  if (t == NULL && k) return;\n  h();\n}\n").is_empty());
    }
}
