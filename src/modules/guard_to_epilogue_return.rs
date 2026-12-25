//! A `void` function's `if (x > 0) { S }` whose branch the target sends to the epilogue, where the draft's goes on to
//! the code after the enclosing block: the source returned there, `if (x <= 0) { return; } { S }`.
//!
//! ```text
//!     if (mode == -3) {                  if (mode == -3) {
//!         if (n > 0) {                       if (n <= 0) {
//!             table[n] = 0x20;                   return;
//!         }                      ->          }
//!     }                                      { table[n] = 0x20; }
//!     n += 1;                            }
//!                                        n += 1;
//! ```
//!
//! The one differing row of an N64 function (KMC GCC 2.7.2) was a `blez` to the epilogue against ours to the join,
//! 55 -> 45. Only the tests against zero are read: the target must have a `blez`, `bgtz`, `bltz` or `bgez` into its
//! epilogue and the source an `else`-less `if` whose test that branch skips (`> 0`, `<= 0`, `>= 0`, `< 0`), inside
//! another block, with statements left after it. One child per such `if`, at most four. This changes what runs, so
//! only the target's branch makes it worth offering.

use super::integer_repair_support::{edit, view};
use super::nonvoid_no_return::{items, Item};
use super::pattern_repairs::{finditer, re, rstrip, slice, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guard_to_epilogue_return",
    families: &["guard_to_epilogue_return"],
    needs: &["source", "name", "asm"],
    order: 66,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "guard_to_epilogue_return";

/// (branch that skips the body, the body's test, its negation)
const TESTS: [(&str, &str, &str); 4] = [("blez", ">", "<="), ("bgtz", "<=", ">"), ("bltz", ">=", "<"), ("bgez", "<", ">=")];

/// The zero-test branches of the target that go to its epilogue.
fn exits(asm: &[char]) -> Vec<String> {
    let items = items(asm);
    let Some(ret) = items.iter().rposition(|(op, args)| op == "jr" && args == "$ra") else { return vec![] };
    let restore = |(op, args): &Item| {
        op == "label" || op == "nop" || (matches!(op.as_str(), "lw" | "ld" | "lwc1" | "ldc1") && args.ends_with("($sp)"))
    };
    let mut start = ret;
    while start > 0 && restore(&items[start - 1]) {
        start -= 1;
    }
    let labels: Vec<&str> = items[start..ret].iter().filter(|(op, _)| op == "label").map(|(_, a)| a.as_str()).collect();
    items[..start]
        .iter()
        .filter(|(op, args)| args.rsplit(',').next().is_some_and(|t| labels.contains(&t.trim())) && op.starts_with('b'))
        .map(|(op, _)| op.strip_suffix('l').unwrap_or(op).to_string())
        .collect()
}

/// The index of the bracket closing the one at `open`.
fn close(text: &[char], open: usize) -> Option<usize> {
    let (a, b) = if text[open] == '(' { ('(', ')') } else { ('{', '}') };
    let mut depth = 0;
    for (i, &c) in text.iter().enumerate().skip(open) {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
    }
    None
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Vec<char>)> {
    let ops = exits(asm);
    if !TESTS.iter().any(|t| ops.iter().any(|o| o == t.0)) {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let nm: String = escape(name).iter().collect();
    let region = rstrip(slice(&part.clean, 0, part.opening));
    if re(&format!(r"\bvoid\s+{nm}\s*\([^()]*\)\s*$")).search(region, 0).is_none() {
        return vec![];
    }
    let clean = &part.clean;
    let Some(last) = clean[..part.end].iter().rposition(|&c| c == '}') else { return vec![] };
    let mut out = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, part.opening, last) {
        let (at, open) = (m[0].unwrap(), m[1].unwrap() - 1);
        // not the braceless body of an `else`, which a second statement would fall out of
        if !matches!(clean[..at].iter().rev().find(|c| !c.is_whitespace()), Some('{' | '}' | ';')) {
            continue;
        }
        let Some(paren) = close(clean, open) else { continue };
        let Some(brace) = (paren + 1..last).find(|&i| !clean[i].is_whitespace()).filter(|&i| clean[i] == '{') else {
            continue;
        };
        let Some(end) = close(clean, brace) else { continue };
        let after: String = clean[end + 1..last].iter().collect();
        // something runs after it, and it is inside another block
        let rest = after.trim_start();
        if rest.starts_with("else") || rest.chars().all(|c| c == '}' || c.is_whitespace()) {
            continue;
        }
        if !clean[part.opening + 1..at].iter().fold(0i32, |d, &c| d + i32::from(c == '{') - i32::from(c == '}')).is_positive() {
            continue;
        }
        let test: String = clean[open + 1..paren].iter().collect();
        if test.contains("&&") || test.contains("||") {
            continue;
        }
        for (op, holds, fails) in TESTS {
            if !ops.iter().any(|o| o == op) || !test.trim_end().ends_with(&format!("{holds} 0")) {
                continue;
            }
            let operator = paren - (test.len() - test.rfind(&format!("{holds} 0")).unwrap_or(0));
            let line = clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
            let indent: String = source[line..at].iter().take_while(|c| c.is_whitespace()).collect();
            let edits: Vec<Edit> = vec![
                (operator, operator + holds.len(), cs(fails)),
                (brace, brace + 1, cs(&format!("{{\n{indent}    return;\n{indent}}}\n{indent}{{"))),
            ];
            out.push((FAMILY.to_string(), edit(source, &edits)));
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let opt_text = |x: &str| if x == "none" { vec![] } else { text(x) };
    match name {
        "guard_to_epilogue_return.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &opt_text(a[2])), |(f, t)| {
            tuple(&[s(&cs(f)), s(t)])
        })),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ASM: &str = "glabel f\n  blez $a1, .L9\n  nop\n  sw $zero, 0($a1)\n.L9:\n  lw $ra, 0x10($sp)\n  jr $ra\n  nop\n";
    const SOURCE: &str = "void f(s32 m, s32 n) {\n    if (m == 3) {\n        if (n > 0) {\n            t[n] = 1;\n        }\n    }\n    u += 1;\n}\n";

    fn run(source: &str, asm: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_skipped_body_becomes_a_return() {
        assert_eq!(
            run(SOURCE, ASM),
            ["void f(s32 m, s32 n) {\n    if (m == 3) {\n        if (n <= 0) {\n            return;\n        }\n        {\n            t[n] = 1;\n        }\n    }\n    u += 1;\n}\n"]
        );
    }

    #[test]
    fn needs_the_targets_branch_and_something_skipped() {
        assert!(run(SOURCE, &ASM.replace("blez", "beqz")).is_empty());
        assert!(run(&SOURCE.replace("    u += 1;\n", ""), ASM).is_empty());
    }
}
