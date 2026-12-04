//! Rust-only repair: the calls after an `if`/`else` whose arms both end with calls to the same function, copied into the
//! end of each arm.
//!
//! ```text
//! if (c) {                     if (c) {
//!     x = A;                       x = A;
//!     f(p, x);                     f(p, x);
//! } else {                         f(q, x);
//!     x = B;               ->  } else {
//!     g(x);                        x = B;
//!     f(p, x);                     g(x);
//! }                                f(p, x);
//! f(q, x);                         f(q, x);
//!                              }
//! ```
//!
//! GCC's cross-jumping merges the identical tails of both arms back into one copy, so the original's per-arm calls look
//! like one call after the join; written after the join, the call's arguments are computed once there and take other
//! registers. The run of calls to the same function right after the `if`/`else` is copied into both arms (the whole
//! run, then its first call). On a 2,433-instruction SN GCC 2.8.1 N64 menu renderer, the status text's second line
//! written in both arms took it from 3541 to 2421; `call_into_arms` (for one call m2c merged after a chain) did not
//! reach it. Proposals; the byte judge decides.
use super::nested_else_disjunction::close;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "trailing_call_into_arms",
    families: &["trailing_call_into_arms"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
const FAMILY: &str = "trailing_call_into_arms";
const LIMIT: usize = 8;

/// The callee of a one-line call statement `f(...);`.
fn callee(line: &str) -> Option<&str> {
    let t = line.trim();
    if !t.ends_with(");") || t.contains(" = ") {
        return None;
    }
    let name = t.split('(').next()?.trim();
    (!name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !["if", "while", "for", "switch", "return"].contains(&name)).then_some(name)
}

pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let text: String = source.iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut out = Vec::new();
    for o in 0..lines.len() {
        let t = lines[o].trim();
        if !(t.starts_with("if (") && t.ends_with(") {")) {
            continue;
        }
        let Some(e) = close(&lines, o) else { continue };
        if lines[e].trim() != "} else {" {
            continue;
        }
        let Some(end) = close(&lines, e) else { continue };
        if lines[end].trim() != "}" || e < o + 2 || end < e + 2 {
            continue;
        }
        let (Some(c1), Some(c2)) = (callee(lines[e - 1]), callee(lines[end - 1])) else { continue };
        if c1 != c2 {
            continue;
        }
        let mut run = end + 1;
        while run < lines.len() && callee(lines[run]) == Some(c1) {
            run += 1;
        }
        if run == end + 1 {
            continue;
        }
        let inner: String = lines[e - 1].chars().take_while(|c| c.is_whitespace()).collect();
        for stop in [run, end + 1 + 1] {
            if stop > run {
                continue;
            }
            let moved: Vec<String> = lines[end + 1..stop].iter().map(|l| format!("{inner}{}", l.trim())).collect();
            let mut new: Vec<String> = lines[..e].iter().map(|l| l.to_string()).collect();
            new.extend(moved.iter().cloned());
            new.extend(lines[e..end].iter().map(|l| l.to_string()));
            new.extend(moved.iter().cloned());
            new.push(lines[end].to_string());
            new.extend(lines[stop..].iter().map(|l| l.to_string()));
            out.push((cs(FAMILY), cs(&new.join("\n"))));
            if run == end + 2 {
                break;
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "trailing_call_into_arms.variants" || a.len() < 2 {
        return None;
    }
    let v = variants(&text(a[0]), &text(a[1]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void func(void) {\n    if (c) {\n        x = A;\n        f(p, x);\n    } else {\n        x = B;\n        g(x);\n        f(p, x);\n    }\n    f(q, x);\n    h();\n}\n";

    fn children(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("func")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn copies_the_call_into_both_arms() {
        let found = children(SOURCE);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0], "void func(void) {\n    if (c) {\n        x = A;\n        f(p, x);\n        f(q, x);\n    } else {\n        x = B;\n        g(x);\n        f(p, x);\n        f(q, x);\n    }\n    h();\n}\n");
    }

    #[test]
    fn not_for_another_callee() {
        assert!(children(&SOURCE.replace("    f(q, x);\n    h();", "    h(q, x);\n    h();")).is_empty());
        assert!(children(&SOURCE.replace("        g(x);\n        f(p, x);", "        f(p, x);\n        g(x);")).is_empty());
    }
}
