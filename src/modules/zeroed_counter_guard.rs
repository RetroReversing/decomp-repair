//! zeroed_counter_guard: the guard of a `do { } while (i < n)` loop written as the comparison of the just-zeroed
//! counter with the bound (`i = 0; .. if (i < n) { do { .. } while (i < n2); }`) instead of `if (n > 0)`.
//!
//! cse folds `0 < n` into the signed `n > 0` the target branches on (`blez`), whatever `n`'s type (an unsigned byte
//! compared `> 0` is folded to `!= 0`, a `beqz`, before RTL exists). The folded comparison leaves combine a dead
//! condition register that it keeps alive with a `use` at the next block, and global.c gives that register a stack slot:
//! the frame grows by eight bytes, after every other frame object. On a 775-instruction results-menu drawer (SN64 GCC
//! 2.7.2, `-G0 -mips3 -O1`) that slot was the last difference (22 frame rows -> 0, with `narrow_param_stack_knr`; the older `guard_counter_compare` rewrites `n != 0` guards, not this one).
//! Hypothesis from the combine and greg dumps; SN's 2.7.2 source is not published.
//!
//! Children: one per guard `if (EXPR > 0)` (an outer cast on `EXPR` dropped) whose counter is zeroed in one of the four
//! statements before it and is compared again in a `while (COUNTER <` inside the guarded block.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "zeroed_counter_guard";
const LIMIT: usize = 4;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 174,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn ok(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Index just past the bracket matching `t[at]`.
fn close(t: &[u8], at: usize, open: u8, shut: u8) -> Option<usize> {
    let mut depth = 0;
    for (i, &c) in t.iter().enumerate().skip(at) {
        if c == open {
            depth += 1;
        } else if c == shut {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// `(TYPE) EXPR` -> `EXPR` for a simple type name in the cast.
fn uncast(e: &str) -> &str {
    let e = e.trim();
    if let Some(rest) = e.strip_prefix('(') {
        if let Some(p) = rest.find(')') {
            let ty = &rest[..p];
            let after = rest[p + 1..].trim_start();
            if !ty.is_empty() && ty.chars().all(|c| ok(c) || c == ' ') && !after.is_empty() {
                return after;
            }
        }
    }
    e
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let mut out = vec![];
    if !text.is_ascii() {
        return out;
    }
    let b = text.as_bytes();
    let Some(head) = text.find(&format!("{name}(")) else { return out };
    let mut at = head;
    while let Some(p) = text[at..].find("if (") {
        let i = at + p;
        at = i + 4;
        if i > 0 && ok(b[i - 1] as char) {
            continue;
        }
        let paren = i + 3;
        let Some(cend) = close(b, paren, b'(', b')') else { continue };
        let cond = text[paren + 1..cend - 1].trim();
        let Some(lhs) = cond.strip_suffix("> 0").map(str::trim_end) else { continue };
        if lhs.ends_with(['>', '<', '=', '!', '-']) || lhs.contains("&&") || lhs.contains("||") {
            continue;
        }
        let expr = uncast(lhs);
        // the guarded block
        let open = cend + text[cend..].len() - text[cend..].trim_start().len();
        if b.get(open) != Some(&b'{') {
            continue;
        }
        let Some(bend) = close(b, open, b'{', b'}') else { continue };
        let block = &text[open..bend];
        // the counter: `V = 0;` in the four statements before the `if`
        let line_start = text[..i].rfind('\n').map_or(0, |p| p + 1);
        let before: Vec<&str> = text[..line_start].lines().rev().take(4).collect();
        for stmt in before {
            let s = stmt.trim();
            if s.contains(['{', '}']) {
                break;
            }
            let Some(var) = s.strip_suffix(" = 0;") else { continue };
            if var.is_empty() || !var.chars().all(ok) {
                continue;
            }
            if !block.contains(&format!("while ({var} <")) {
                continue;
            }
            let child = format!("{}if ({var} < {expr}){}", &text[..i], &text[cend..]);
            let item = (cs(FAMILY), cs(&child));
            if !out.contains(&item) {
                out.push(item);
            }
            break;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zeroed_counter_guard.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn compares_the_zeroed_counter_with_the_bound() {
        let src = "void f(void)\n{\n  i = 0;\n  n = h[6];\n  p = h;\n  if ((s16) n > 0)\n  {\n    do\n    {\n      g(i);\n      i += 1;\n    }\n    while (i < p[6]);\n  }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("  p = h;\n  if (i < n)\n  {\n"), "{}", out[0]);
    }

    #[test]
    fn needs_the_counter_zeroed_before_and_tested_in_the_loop() {
        assert!(run("void f(void)\n{\n  n = h[6];\n  if (n > 0)\n  {\n    do { i++; } while (i < n);\n  }\n}\n").is_empty());
        assert!(run("void f(void)\n{\n  i = 0;\n  if (n > 0)\n  {\n    do { j++; } while (j < n);\n  }\n}\n").is_empty());
        assert!(run("void f(void)\n{\n  i = 0;\n  if (n >= 0)\n  {\n    do { i++; } while (i < n);\n  }\n}\n").is_empty());
    }
}
