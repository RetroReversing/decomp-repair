//! or_exit_split: an early exit taken on either of two tests (`if (id == 1 || id == 3) continue;`), written as
//! one `if` per test (`if (id == 1) continue; if (id == 3) continue;`); and a guarded one
//! (`if (!all && (id == 1 || id == 3)) continue;`) as the guard's block holding one `if` per test.
//!
//! GCC 2.x `fold` (fold_truthop, BRANCH_COST > 1) merges `a == K1 || a == K2` on a simple operand (a local, a
//! parameter) into one non-short-circuit `|` of two set-on-compare values (`xori; sltiu; xori; sltiu; or; bnez`),
//! whatever the parentheses or negation; the original's separate statements each compile to their own `beq`.
//! A KMC GCC 2.7.2 -O1 collision sweep (884 instructions) skipped an entry kind with
//! `lbu v1; beq v1, 2; lbu all; bnez all; beq v1, 1; beq v1, 3`: every `||` / `&&` spelling of the test scored
//! 1514 with the setcc run, the split form 254 (and 0 with three later steps). No family wrote an `||` exit as
//! separate statements: `or_arm_split` duplicates a body behind each operand, which is a different shape when the
//! body is a jump.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "or_exit_split";
const LIMIT: usize = 16;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// The index of the `)` matching the `(` at `open`.
fn close(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (i, &c) in text.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

/// Top-level (depth 0) split points of `text` on the two-character operator `op`; empty when there are none, or
/// when a `?` or `,` at depth 0 makes the split unsafe.
fn split_top(text: &[char], op: char) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin, mut at) = (vec![], 0i32, 0usize, 0usize);
    while at < text.len() {
        let c = text[at];
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        if depth == 0 && c == op && text.get(at + 1) == Some(&op) {
            spans.push((begin, at));
            begin = at + 2;
            at += 2;
            continue;
        }
        if depth == 0 && (c == '?' || c == ',') {
            return vec![];
        }
        at += 1;
    }
    if spans.is_empty() {
        return spans;
    }
    spans.push((begin, text.len()));
    spans
}

fn trim(text: &[char]) -> &[char] {
    let mut a = 0;
    let mut b = text.len();
    while a < b && text[a].is_whitespace() {
        a += 1;
    }
    while b > a && text[b - 1].is_whitespace() {
        b -= 1;
    }
    &text[a..b]
}

/// `( X )` wrapping the whole text, with the brackets matching each other: `X`.
fn unwrap(text: &[char]) -> &[char] {
    let t = trim(text);
    if t.first() == Some(&'(') && close(t, 0) == Some(t.len() - 1) {
        return unwrap(&t[1..t.len() - 1]);
    }
    t
}

/// The jump statement after the condition: `continue;`, `break;`, `return;`, `return X;`, `goto L;`, optionally in
/// braces. Its text (without braces) and where it ends.
fn exit_statement(source: &[char], from: usize) -> Option<(String, usize)> {
    let mut at = from;
    while at < source.len() && source[at].is_whitespace() {
        at += 1;
    }
    let braced = source.get(at) == Some(&'{');
    let start = if braced { at + 1 } else { at };
    let semi = (start..source.len()).find(|&i| source[i] == ';')?;
    let stmt: String = trim(&source[start..=semi]).iter().collect();
    let words: Vec<&str> = stmt.trim_end_matches(';').split_whitespace().collect();
    let ok = match words.first() {
        Some(&"continue") | Some(&"break") => words.len() == 1,
        Some(&"return") => !stmt.contains('('),
        Some(&"goto") => words.len() == 2,
        _ => false,
    };
    if !ok || stmt.contains('{') || stmt.contains('}') {
        return None;
    }
    let mut end = semi + 1;
    if braced {
        while end < source.len() && source[end].is_whitespace() {
            end += 1;
        }
        if source.get(end) != Some(&'}') {
            return None;
        }
        end += 1;
    }
    Some((stmt, end))
}

fn indent_of(source: &[char], at: usize) -> String {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..at].iter().take_while(|c| **c == ' ' || **c == '\t').collect()
}

fn word_before(source: &[char], at: usize) -> bool {
    at > 0 && (source[at - 1].is_ascii_alphanumeric() || source[at - 1] == '_')
}

/// `(family, child)` for each `if (A || B) J;` and `if (G && (A || B)) J;`, at most `LIMIT`.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = vec![];
    let key = cs("if");
    let mut at = 0;
    while at + 2 < source.len() && out.len() < LIMIT {
        if source[at..at + 2] != key[..] || word_before(source, at) || source[at + 2].is_ascii_alphanumeric() || source[at + 2] == '_' {
            at += 1;
            continue;
        }
        let start = at;
        at += 2;
        // only a statement of its own: not an `else if`, nor the unbraced body of another `if`/loop
        let before = source[..start].iter().rposition(|c| !c.is_whitespace());
        if let Some(b) = before {
            if !matches!(source[b], ';' | '{' | '}' | ':') {
                continue;
            }
        }
        let mut open = at;
        while open < source.len() && source[open].is_whitespace() {
            open += 1;
        }
        if source.get(open) != Some(&'(') {
            continue;
        }
        let Some(shut) = close(source, open) else { continue };
        let condition = &source[open + 1..shut];
        let Some((exit, end)) = exit_statement(source, shut + 1) else { continue };
        // the `if` must not be an `else if`'s nor have its own `else`
        let mut next = end;
        while next < source.len() && source[next].is_whitespace() {
            next += 1;
        }
        if source[next..].starts_with(&cs("else")) {
            continue;
        }
        let pad = indent_of(source, start);
        let inner = format!("{pad}    ");
        let tests: Vec<String>;
        let mut guard: Option<String> = None;
        let ors = split_top(unwrap(condition), '|');
        if !ors.is_empty() {
            let c = unwrap(condition);
            tests = ors.iter().map(|&(a, b)| unwrap(&c[a..b]).iter().collect()).collect();
        } else {
            let c = unwrap(condition);
            let ands = split_top(c, '&');
            if ands.len() != 2 {
                continue;
            }
            let last = unwrap(&c[ands[1].0..ands[1].1]);
            let inner_ors = split_top(last, '|');
            if inner_ors.is_empty() {
                continue;
            }
            guard = Some(trim(&c[ands[0].0..ands[0].1]).iter().collect());
            tests = inner_ors.iter().map(|&(a, b)| unwrap(&last[a..b]).iter().collect()).collect();
        }
        if tests.iter().any(|t| t.is_empty()) {
            continue;
        }
        let text = match &guard {
            None => tests
                .iter()
                .enumerate()
                .map(|(i, t)| format!("{}if ({t}) {exit}", if i == 0 { String::new() } else { format!("\n{pad}") }))
                .collect::<String>(),
            Some(g) => {
                let body: String = tests.iter().map(|t| format!("{inner}if ({t}) {exit}\n")).collect();
                format!("if ({g}) {{\n{body}{pad}}}")
            }
        };
        let mut child: Vec<char> = source[..start].to_vec();
        child.extend(text.chars());
        child.extend_from_slice(&source[end..]);
        out.push((cs(FAMILY), child));
        at = end;
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_exit_split.variants" => {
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
    fn splits_a_guarded_or_continue() {
        let src = "void f(u8 all) {\n    for (;;) {\n        if (id == 2) continue;\n        if (!all && (id == 1 || id == 3)) {\n            continue;\n        }\n        g();\n    }\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        if (!all) {\n            if (id == 1) continue;\n            if (id == 3) continue;\n        }\n        g();"), "{}", out[0]);
    }

    #[test]
    fn splits_a_plain_or_return() {
        let out = one("s32 f(s32 a) {\n    if ((a == 1) || a == 3) return 0;\n    return 1;\n}\n");
        assert_eq!(out, vec!["s32 f(s32 a) {\n    if (a == 1) return 0;\n    if (a == 3) return 0;\n    return 1;\n}\n".to_string()]);
    }

    #[test]
    fn leaves_bodies_elses_and_commas_alone() {
        assert!(one("void f(void) {\n    if (a || b) g();\n}\n").is_empty());
        assert!(one("void f(void) {\n    if (a || b) return;\n    else g();\n}\n").is_empty());
        assert!(one("void f(void) {\n    if (a ? b : c || d) return;\n}\n").is_empty());
        assert!(one("void f(void) {\n    if (a && b) return;\n}\n").is_empty());
        assert!(one("void f(void) {\n    if (c) g();\n    else if (a || b) return;\n}\n").is_empty());
        assert!(one("void f(void) {\n    while (c) if (a || b) break;\n}\n").is_empty());
    }
}
