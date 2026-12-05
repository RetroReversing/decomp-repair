//! Rust-only repair: a nested `if` whose inner else and outer else are the same statements, written as one `if` with a
//! disjunction.
//!
//! ```text
//! if (a == 0) {                      if (a != 0 || b != 0) {
//!     if (b == 0) { T } else { E }       E
//! } else {                       ->  } else {
//!     E                                  T
//! }                                  }
//! ```
//!
//! m2c writes the original's `if (a || b) E else T` as two nested tests with `E` copied into both else arms. GCC lays
//! out a disjunction with the shared arm first, which gives the target's `beql` (likely branch) to `T`, where the nested
//! form gives `bnel` and a different block order. On a 2,433-instruction SN GCC 2.8.1 N64 menu renderer, this rewrite
//! of one text choice took it from 4076 to 3541. Proposals; the byte judge decides.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "nested_else_disjunction",
    families: &["nested_else_disjunction"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "nested_else_disjunction";
const LIMIT: usize = 8;

/// The line closing the block opened on line `open` (brace depth back to zero).
pub(crate) fn close(lines: &[&str], open: usize) -> Option<usize> {
    let mut depth = 0i32;
    let mut opened = false;
    for (j, l) in lines.iter().enumerate().skip(open) {
        // on the opening line, only its last `{` counts (`} else {` closes the arm before it)
        let from = if j == open { l.rfind('{')? } else { 0 };
        for ch in l[from..].chars() {
            if ch == '{' {
                depth += 1;
                opened = true;
            } else if ch == '}' {
                depth -= 1;
                if opened && depth == 0 {
                    return Some(j);
                }
            }
        }
    }
    None
}

/// `!(cond)` for one comparison, flipping its operator when it has exactly one.
fn negate(c: &str) -> String {
    let c = c.trim();
    let ops = [("==", "!="), ("!=", "=="), (">=", "<"), ("<=", ">"), (">", "<="), ("<", ">=")];
    if !c.contains("&&") && !c.contains("||") && !c.contains('?') {
        for (op, neg) in ops {
            let found: Vec<_> = c.match_indices(&format!(" {op} ")).collect();
            if found.len() == 1 {
                let i = found[0].0;
                return format!("{} {neg} {}", c[..i].trim(), c[i + op.len() + 2..].trim());
            }
        }
    }
    format!("!({c})")
}

fn cond_of<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    line.trim().strip_prefix(prefix).and_then(|r| r.strip_suffix(") {"))
}

fn dedent(lines: &[&str], n: usize) -> Vec<String> {
    lines.iter().map(|l| if l.len() >= n && l[..n].trim().is_empty() { l[n..].to_string() } else { l.trim_start().to_string() }).collect()
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for o in 0..lines.len() {
        let Some(a) = cond_of(lines[o], "if (") else { continue };
        let Some(i) = (o + 1 < lines.len()).then_some(o + 1) else { continue };
        let Some(b) = cond_of(lines[i], "if (") else { continue };
        // inner: if (b) { T } else { E }
        let Some(ie) = close(&lines, i) else { continue };
        if lines[ie].trim() != "} else {" {
            continue;
        }
        let Some(iend) = close(&lines, ie) else { continue };
        if lines[iend].trim() != "}" {
            continue;
        }
        // outer: the inner if is its whole then-arm, then } else { E }
        let Some(oe) = close(&lines, o) else { continue };
        if oe != iend + 1 || lines[oe].trim() != "} else {" {
            continue;
        }
        let Some(oend) = close(&lines, oe) else { continue };
        if lines[oend].trim() != "}" {
            continue;
        }
        let t: Vec<&str> = lines[i + 1..ie].to_vec();
        let e_in: Vec<String> = lines[ie + 1..iend].iter().map(|l| l.trim().to_string()).collect();
        let e_out: Vec<String> = lines[oe + 1..oend].iter().map(|l| l.trim().to_string()).collect();
        if e_in.is_empty() || e_in != e_out {
            continue;
        }
        let indent: String = lines[o].chars().take_while(|c| c.is_whitespace()).collect();
        let mut new: Vec<String> = lines[..o].iter().map(|l| l.to_string()).collect();
        new.push(format!("{indent}if ({} || {}) {{", negate(a), negate(b)));
        new.extend(lines[oe + 1..oend].iter().map(|l| l.to_string()));
        new.push(format!("{indent}}} else {{"));
        new.extend(dedent(&t, 4));
        new.push(format!("{indent}}}"));
        new.extend(lines[oend + 1..].iter().map(|l| l.to_string()));
        out.push((cs(FAMILY), cs(&new.join("\n"))));
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "nested_else_disjunction.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(void) {\n    if (a == 0) {\n        if (b == 0) {\n            f(1);\n        } else {\n            f(2);\n        }\n    } else {\n        f(2);\n    }\n    g();\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn writes_the_disjunction() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], "void func(void) {\n    if (a != 0 || b != 0) {\n        f(2);\n    } else {\n        f(1);\n    }\n    g();\n}\n");
    }

    #[test]
    fn not_when_the_else_arms_differ() {
        assert!(children(&SOURCE.replace("    } else {\n        f(2);\n    }", "    } else {\n        f(3);\n    }")).is_empty());
    }
}
