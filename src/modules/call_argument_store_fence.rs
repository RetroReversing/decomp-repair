//! call_argument_store_fence: a store of the value a call is about to receive, written just before the call, fenced
//! in a one-shot scope so it stays above the call's argument set-up.
//!
//! ```text
//!     p->state = 2;                        do { p->state = 2; } while (0);
//!     f(obj, 2);                    ->     f(obj, 2);
//! ```
//!
//! GCC's first scheduler (`sched.c`) ranks the store by the longest chain above it: the store waits for the constant's
//! `li`, which itself waits on the previous call (a pseudo that crosses no call depends on the last one), so it ranks
//! one above the argument moves and is placed right before the `jal`: `li v0,2; move a0,s2; move a1,v0; sw v0,0(s1)`.
//! The target had the store first (`li v0,2; sw v0,0(s1); move a0,s2; move a1,v0`), which is what a scheduling
//! boundary between the store and the call gives: the loop notes of a `do { } while (0)` end the scheduling block there.
//! Found on an 1100-instruction N64 game-object state handler (SN GCC 2.8.1, `-G0 -mips3 -O2`), where about ten other
//! spellings (a constant local, a read-back of the field, the store inside the argument, a `volatile` store, the
//! value's own variable) all kept the store after the moves. The fixed order also decides which arms' tails jump2
//! cross-jumps, so later arms in such a function move too.
//!
//! Offered one store at a time: a memory store (`->`, `[`, `*` or m2c's field macro on the left) whose right side is a
//! literal or a plain variable, directly followed by a call statement that passes that same text as an argument, and
//! not already the only statement of a `do { } while (0)`. Proposals; the byte judge decides.

use super::integer_repair_support::view;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "call_argument_store_fence";
const LIMIT: usize = 16;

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

fn is_ident(s: &str) -> bool {
    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// An integer literal as m2c and people write it: `2`, `-1`, `0x1A`, `3U`, `(u8) 1` is not one.
fn is_literal(s: &str) -> bool {
    let t = s.strip_prefix('-').unwrap_or(s);
    let t = t.trim_end_matches(|c| c == 'U' || c == 'u' || c == 'L' || c == 'l');
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// `LHS = V;` with LHS a memory reference and V a literal or a variable: (LHS, V).
fn memory_store(line: &str) -> Option<(&str, &str)> {
    let t = line.trim().strip_suffix(';')?;
    let at = t.find(" = ")?;
    let (lhs, value) = (t[..at].trim(), t[at + 3..].trim());
    if value.contains('=') || !(is_literal(value) || is_ident(value)) {
        return None;
    }
    let memory = lhs.contains("->") || lhs.contains('[') || lhs.starts_with('*') || lhs.starts_with("M2C_FIELD(");
    let balanced = lhs.matches('(').count() == lhs.matches(')').count();
    (memory && balanced && !lhs.contains(" = ")).then_some((lhs, value))
}

/// `f(a, b, ...);`: the top-level argument texts of a call statement.
fn call_arguments(line: &str) -> Option<Vec<String>> {
    let t = line.trim().strip_suffix(';')?;
    let open = t.find('(')?;
    if !is_ident(t[..open].trim()) || !t.ends_with(')') || matches!(t[..open].trim(), "if" | "while" | "for" | "switch" | "return" | "sizeof") {
        return None;
    }
    let inner = &t[open + 1..t.len() - 1];
    let mut depth = 0i32;
    let mut args = vec![];
    let mut start = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ',' if depth == 0 => {
                args.push(inner[start..i].trim().to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if depth != 0 {
        return None;
    }
    args.push(inner[start..].trim().to_string());
    Some(args)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body: String = part.body().iter().collect();
    let original: String = source[part.opening + 1..part.end - 1].iter().collect();
    let lines: Vec<&str> = original.split('\n').collect();
    let clean: Vec<&str> = body.split('\n').collect();
    if lines.len() != clean.len() {
        return vec![];
    }
    let mut bodies: Vec<String> = Vec::new();
    for i in 0..clean.len() {
        let Some((_, value)) = memory_store(clean[i]) else { continue };
        let Some(next) = clean.get(i + 1) else { continue };
        let Some(args) = call_arguments(next) else { continue };
        if !args.iter().any(|a| a == value) {
            continue;
        }
        if i > 0 && clean[i - 1].trim().ends_with("do {") {
            continue;
        }
        // the raw line must be the same statement (no comment in it)
        if lines[i].trim() != clean[i].trim() {
            continue;
        }
        let indent: String = lines[i].chars().take_while(|c| c.is_whitespace()).collect();
        let mut out: Vec<String> = lines.iter().map(|s| s.to_string()).collect();
        out[i] = format!("{indent}do {{ {} }} while (0);", lines[i].trim());
        bodies.push(out.join("\n"));
    }
    bodies
        .into_iter()
        .take(LIMIT)
        .map(|b| {
            let mut child: Vec<char> = source[..part.opening + 1].to_vec();
            child.extend(b.chars());
            child.extend(source[part.end - 1..].iter());
            (cs(FAMILY), child)
        })
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_argument_store_fence.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).iter().map(|(_, c)| c.iter().collect()).collect()
    }

    const SOURCE: &str = "void f(void *a, s32 *p) {\n    g(a);\n    M2C_FIELD(p, u32 *, 0) = 2;\n    h(a, 2);\n    p[1] = 0;\n}\n";

    #[test]
    fn fences_a_store_of_the_next_calls_argument() {
        let t = texts(SOURCE);
        assert_eq!(t.len(), 1, "{}", t.join("\n--\n"));
        assert!(t[0].contains("    g(a);\n    do { M2C_FIELD(p, u32 *, 0) = 2; } while (0);\n    h(a, 2);\n"), "{}", t[0]);
    }

    #[test]
    fn a_variable_value_too() {
        let src = "void f(void *a, s32 *p, s32 k) {\n    p->x = k;\n    h(a, k);\n}\n";
        let t = texts(src);
        assert_eq!(t.len(), 1);
        assert!(t[0].contains("    do { p->x = k; } while (0);\n    h(a, k);\n"), "{}", t[0]);
    }

    #[test]
    fn declines_another_value_a_local_or_a_fenced_store() {
        assert!(texts(&SOURCE.replace("h(a, 2)", "h(a, 3)")).is_empty());
        assert!(texts("void f(void *a) {\n    s32 x;\n    x = 2;\n    h(a, 2);\n}\n").is_empty());
        assert!(texts(&SOURCE.replace("    M2C_FIELD(p, u32 *, 0) = 2;\n", "    do {\n    M2C_FIELD(p, u32 *, 0) = 2;\n    } while (0);\n")).is_empty());
        assert!(texts(&SOURCE.replace("    h(a, 2);\n", "    if (h(a, 2)) {}\n")).is_empty());
    }
}
