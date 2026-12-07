//! An assignment just before an `if`/`else` that one arm overwrites before reading
//! (`x = E; if (c) { A } else { x = F; B }`), moved into the other arm as its first statement
//! (`if (c) { x = E; A } else { x = F; B }`).
//!
//! The program is the same (E and the condition have no side effects), but GCC 2.7.2 lays the
//! blocks out differently: with the copy above the branch, jump.c inverts the test so that the
//! overwriting arm falls through (`bnez` to the other arm at the end of the function), while the
//! copy inside the arm keeps the source order (`beqz` to the overwriting arm, the copy in the
//! branch's delay slot). A 740-instruction texture-rectangle builder (KMC GCC 2.7.2 -O2) had
//! `rows = h; if (h * line <= 0x800) { n = 1; } else { rows = 0x800 / line; ... }`; with `rows = h;`
//! sunk into the first arm the branch, its delay slot and the registers of the whole function
//! matched (1185 -> 620).

use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "overwritten_init_arm_sink",
    families: &["overwritten_init_arm_sink"],
    needs: &["source", "name"],
    order: 180,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "overwritten_init_arm_sink";
const LIMIT: usize = 8;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn ident(s: &str) -> bool {
    let s = s.trim();
    !s.is_empty() && s.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_') && s.chars().all(is_ident)
}

/// Every place `name` occurs as a whole identifier (not after `.` or `->`).
fn mentions(text: &str, name: &str) -> Vec<usize> {
    let b: Vec<char> = text.chars().collect();
    let n: Vec<char> = name.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i + n.len() <= b.len() {
        if b[i..i + n.len()] == n[..]
            && (i == 0 || !(is_ident(b[i - 1]) || b[i - 1] == '.' || (b[i - 1] == '>' && i >= 2 && b[i - 2] == '-')))
            && b.get(i + n.len()).is_none_or(|c| !is_ident(*c))
        {
            out.push(i);
            i += n.len();
        } else {
            i += 1;
        }
    }
    out
}

/// No calls, assignments or increments: safe to evaluate later than written.
fn pure(expr: &str) -> bool {
    let b: Vec<char> = expr.chars().collect();
    for (i, c) in b.iter().enumerate() {
        if *c == '(' && i > 0 && {
            let mut j = i;
            while j > 0 && b[j - 1] == ' ' {
                j -= 1;
            }
            j > 0 && is_ident(b[j - 1]) && !ends_with_keyword(&b[..j])
        } {
            return false;
        }
        if *c == '=' {
            let prev = if i > 0 { b[i - 1] } else { ' ' };
            let next = b.get(i + 1).copied().unwrap_or(' ');
            if next != '=' && !matches!(prev, '=' | '!' | '<' | '>') {
                return false;
            }
        }
    }
    !expr.contains("++") && !expr.contains("--")
}

fn ends_with_keyword(b: &[char]) -> bool {
    let s: String = b.iter().collect();
    ["sizeof", "if", "while", "return"].iter().any(|k| s.ends_with(k) && {
        let n = s.len() - k.len();
        n == 0 || !s[..n].chars().last().is_some_and(is_ident)
    })
}

/// `x = E;` at the start of `line` (not a declaration, not `==`): x and E.
fn assignment(line: &str) -> Option<(String, String)> {
    let body = line.trim().strip_suffix(';')?;
    let (lhs, rhs) = body.split_once('=')?;
    if !ident(lhs) || rhs.starts_with('=') || lhs.ends_with(['!', '<', '>', '+', '-', '*', '/', '&', '|', '^', '%']) {
        return None;
    }
    Some((lhs.trim().to_string(), rhs.trim().to_string()))
}

/// The arm's statements start overwriting `x` (its first mention is `x = ...;` at the arm's own
/// level, whose value does not read x).
fn overwrites_first(arm: &[&str], x: &str) -> bool {
    let mut depth = 0i32;
    for line in arm {
        let found = !mentions(line, x).is_empty();
        if found {
            return depth == 0
                && assignment(line).is_some_and(|(lhs, rhs)| lhs == x && mentions(&rhs, x).is_empty());
        }
        depth += line.matches('{').count() as i32 - line.matches('}').count() as i32;
        if depth < 0 {
            return false;
        }
    }
    false
}

/// The line index of the `}` closing the block opened at the end of `lines[start]`.
fn close_of(lines: &[&str], start: usize) -> Option<usize> {
    let mut depth = 0i32;
    for (k, line) in lines.iter().enumerate().skip(start) {
        // on the opening line, only what follows its last `{` (a `} else {` closes the arm before it)
        let from = if k == start { line.rfind('{')? } else { 0 };
        for c in line[from..].chars() {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some(k);
                }
            }
        }
    }
    None
}

/// One child per `x = E;` directly above an `if (c) {..} else {..}` whose one arm overwrites x first.
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut out = Vec::new();
    for i in 0..lines.len().saturating_sub(1) {
        if out.len() >= LIMIT {
            break;
        }
        let Some((x, e)) = assignment(lines[i]) else { continue };
        if !pure(&e) {
            continue;
        }
        let head = lines[i + 1].trim();
        let Some(cond) = head.strip_prefix("if (").and_then(|c| c.strip_suffix(") {")) else { continue };
        if !pure(cond) || !mentions(cond, &x).is_empty() {
            continue;
        }
        let Some(mid) = close_of(&lines, i + 1) else { continue };
        if lines[mid].trim() != "} else {" {
            continue;
        }
        let Some(end) = close_of(&lines, mid) else { continue };
        if lines[end].trim() != "}" {
            continue;
        }
        let then_arm = &lines[i + 2..mid];
        let else_arm = &lines[mid + 1..end];
        let indent: String = lines[i].chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        let copy = format!("{indent}    {x} = {e};\n");
        // E's operands must not change between the assignment and the arm's head: the condition
        // is pure, so only the arm the copy lands in matters, and it lands first.
        let target = if overwrites_first(else_arm, &x) && !overwrites_first(then_arm, &x) {
            i + 2
        } else if overwrites_first(then_arm, &x) && !overwrites_first(else_arm, &x) {
            mid + 1
        } else {
            continue;
        };
        let mut next = String::new();
        next.push_str(&lines[..i].concat());
        next.push_str(&lines[i + 1..target].concat());
        next.push_str(&copy);
        next.push_str(&lines[target..].concat());
        out.push((cs(FAMILY), next.chars().collect()));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "overwritten_init_arm_sink.variants" => {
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
    fn sinks_into_the_arm_that_keeps_it() {
        let src = "void f(s32 h, s32 line) {\n    rows = h;\n    if (h * line <= 0x800) {\n        n = 1;\n    } else {\n        rows = 0x800 / line;\n        n = h / rows;\n    }\n    g(rows, n);\n}\n";
        assert_eq!(
            run(src),
            vec!["void f(s32 h, s32 line) {\n    if (h * line <= 0x800) {\n        rows = h;\n        n = 1;\n    } else {\n        rows = 0x800 / line;\n        n = h / rows;\n    }\n    g(rows, n);\n}\n"]
        );
    }

    #[test]
    fn then_arm_overwrites_so_else_gets_it() {
        let src = "void f(s32 a) {\n    v = a;\n    if (a > 3) {\n        v = 3;\n    } else {\n        g();\n    }\n    h(v);\n}\n";
        assert_eq!(run(src), vec!["void f(s32 a) {\n    if (a > 3) {\n        v = 3;\n    } else {\n        v = a;\n        g();\n    }\n    h(v);\n}\n"]);
    }

    #[test]
    fn leaves_unsafe_shapes_alone() {
        // the condition reads x
        assert!(run("void f(s32 h) {\n    r = h;\n    if (r > 2) {\n        n = 1;\n    } else {\n        r = 2;\n    }\n}\n").is_empty());
        // the value has a call
        assert!(run("void f(s32 h) {\n    r = g();\n    if (h > 2) {\n        n = 1;\n    } else {\n        r = 2;\n    }\n}\n").is_empty());
        // the condition has a call
        assert!(run("void f(s32 h) {\n    r = h;\n    if (g(h)) {\n        n = 1;\n    } else {\n        r = 2;\n    }\n}\n").is_empty());
        // the other arm reads x before writing it
        assert!(run("void f(s32 h) {\n    r = h;\n    if (h > 2) {\n        n = 1;\n    } else {\n        r = r + 2;\n    }\n}\n").is_empty());
        // both arms overwrite it (dead store: another repair's business), or neither does
        assert!(run("void f(s32 h) {\n    r = h;\n    if (h > 2) {\n        r = 1;\n    } else {\n        r = 2;\n    }\n}\n").is_empty());
        assert!(run("void f(s32 h) {\n    r = h;\n    if (h > 2) {\n        n = 1;\n    } else {\n        n = 2;\n    }\n}\n").is_empty());
        // the overwrite is nested
        assert!(run("void f(s32 h) {\n    r = h;\n    if (h > 2) {\n        n = 1;\n    } else {\n        if (h) {\n            r = 2;\n        }\n    }\n}\n").is_empty());
    }

    #[test]
    fn dispatch_answers_its_name() {
        assert!(dispatch("overwritten_init_arm_sink.variants", &["void f(s32 h) {\n    r = h;\n}\n", "f"]).is_some());
        assert!(dispatch("other.variants", &["", ""]).is_none());
    }
}
