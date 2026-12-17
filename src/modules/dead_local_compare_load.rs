//! dead_local_compare_load: a memory read that opens an `if`'s comparison (`if (*(s32 *)(T + i) == p->id && ..)`),
//! assigned first to a local of its type that the function has finished with (`v = *(s32 *)(T + i); if (v == ..`).
//!
//! m2c names each register by the first value it held, so a value the game read into the same variable twice comes
//! back as one named temporary (`temp_v0 = p->state;`) and one anonymous read further on. On a C++ N64 game's
//! 70-instruction lookup loop (IDO 7.1, `-O2 -mips2 -G 0`) the table read inside the loop landed in $t3 where the
//! target has $v0, the register of the `temp_v0` that held a state field at the top (25); reading the table entry into
//! `temp_v0` again gave the target's registers (25 -> 5, and with `local_index_inline` 0). Offered for each such `if`
//! and each top-level local of the read's type whose every mention comes before it.
use super::{cs, RustRepairMeta};

const FAMILY: &str = "dead_local_compare_load";
const LIMIT: usize = 8;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 97,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn close_of(s: &str, open: usize, a: char, b: char) -> Option<usize> {
    let mut depth = 0i32;
    for (i, c) in s[open..].char_indices() {
        if c == a {
            depth += 1;
        } else if c == b {
            depth -= 1;
            if depth == 0 {
                return Some(open + i);
            }
        }
    }
    None
}

fn word_at(s: &str, at: usize, w: &str) -> bool {
    let ok = |c: char| c.is_ascii_alphanumeric() || c == '_';
    s[at..].starts_with(w)
        && !s[..at].chars().next_back().is_some_and(ok)
        && !s[at + w.len()..].chars().next().is_some_and(ok)
}

fn mentions(s: &str, w: &str) -> Vec<usize> {
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = s[from..].find(w) {
        let at = from + p;
        if word_at(s, at, w) {
            out.push(at);
        }
        from = at + w.len();
    }
    out
}

/// `*(TYPE *)(...)` at the start of `cond` (after opening parentheses): (start, end, TYPE).
fn leading_deref(cond: &str) -> Option<(usize, usize, String)> {
    let start = cond.len() - cond.trim_start_matches(['(', ' ']).len();
    let rest = &cond[start..];
    let inner = rest.strip_prefix("*(")?;
    let cast_end = close_of(rest, 1, '(', ')')?;
    let ty = inner[..cast_end - 2].trim().strip_suffix('*')?.trim().to_string();
    if ty.is_empty() || ty.contains('*') || ty.contains('(') {
        return None;
    }
    let after = cast_end + 1;
    let group = rest[after..].find(|c: char| c != ' ')? + after;
    if !rest[group..].starts_with('(') {
        return None;
    }
    let end = close_of(rest, group, '(', ')')? + 1;
    let tail = rest[end..].trim_start();
    if !(tail.starts_with("==") || tail.starts_with("!=") || tail.starts_with('<') || tail.starts_with('>')) {
        return None;
    }
    Some((start, start + end, ty))
}

/// `(family, child)`: see the module comment.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let text: String = source.iter().collect();
    let name: String = name.iter().collect();
    let Some(head) = text.find(&format!("{name}(")) else { return vec![] };
    let Some(open) = text[head..].find('{').map(|p| p + head) else { return vec![] };
    let Some(body_end) = close_of(&text, open, '{', '}') else { return vec![] };
    // top-level `TYPE name;` declarations
    let mut locals: Vec<(String, String)> = vec![];
    let mut at = text[open..].find('\n').map_or(open + 1, |p| open + p + 1);
    while at < body_end {
        let end = text[at..].find('\n').map_or(text.len(), |p| at + p + 1);
        let t = text[at..end].trim();
        if t.is_empty() {
            at = end;
            continue;
        }
        let Some(body) = t.strip_suffix(';') else { break };
        if body.contains(['(', '=', '[', ',', '*']) || body.contains("volatile") {
            if body.contains(['(', '=']) {
                break;
            }
            at = end;
            continue;
        }
        let Some((ty, n)) = body.rsplit_once(' ') else { break };
        locals.push((ty.trim().to_string(), n.trim().to_string()));
        at = end;
    }
    // A body on one line (`{ return 0; }`) has its first newline after the closing brace: `at` is then past
    // body_end, and `text[from..body_end]` panicked (a crash report: "byte range starts at 888 but ends at 886").
    let decl_end = at.min(body_end);
    let mut out = vec![];
    let mut from = decl_end;
    while let Some(p) = text[from..body_end].find("if (") {
        let at_if = from + p;
        from = at_if + 4;
        let line_start = text[..at_if].rfind('\n').map_or(0, |q| q + 1);
        let indent = &text[line_start..at_if];
        if !indent.chars().all(|c| c == ' ' || c == '\t') {
            continue;
        }
        let paren = at_if + 3;
        let Some(close) = close_of(&text, paren, '(', ')') else { continue };
        let cond = &text[paren + 1..close];
        let Some((d0, d1, ty)) = leading_deref(cond) else { continue };
        let read = &cond[d0..d1];
        for (lty, local) in &locals {
            if *lty != ty {
                continue;
            }
            let uses = mentions(&text[..body_end], local);
            if uses.iter().all(|&u| u < decl_end) || uses.iter().any(|&u| u >= line_start) {
                continue;
            }
            let child = format!(
                "{}{indent}{local} = {read};\n{indent}if ({}{local}{}{}",
                &text[..line_start],
                &cond[..d0],
                &cond[d1..],
                &text[close..]
            );
            out.push((cs(FAMILY), cs(&child)));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_local_compare_load.variants" => {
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
    fn reads_into_the_finished_local() {
        let src = "s32 f(u8 *arg0) {\n    s32 s0;\n    s32 temp_v0;\n\n    temp_v0 = *(s32 *)(arg0 + 0x14);\n    if (temp_v0 == 2) {\n        return 0;\n    }\n    do {\n        if (*(s32 *)(T + s0 + 0x6EEC) == *(s32 *)(arg0 + 0xD8) && g() == 4) {\n            return 1;\n        }\n        s0 += 4;\n    } while (s0 < 8);\n    return 0;\n}\n";
        let out = one(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("        temp_v0 = *(s32 *)(T + s0 + 0x6EEC);\n        if (temp_v0 == *(s32 *)(arg0 + 0xD8) && g() == 4) {\n"));
    }

    #[test]
    fn a_body_on_one_line_is_left_alone() {
        assert!(one("s32 f(u8 *p) { return *(s32 *)(p + 4) == 2; }\ns32 g(void) {\n    s32 v;\n}\n").is_empty());
        assert!(one("s32 f(u8 *p) { s32 v; if (*(s32 *)(p + 4) == 2) { return 1; } return 0; }\n").is_empty());
    }

    #[test]
    fn needs_a_finished_local_of_the_type() {
        // still read after the `if`
        assert!(one("s32 f(u8 *p) {\n    s32 v;\n\n    v = 1;\n    if (*(s32 *)(p + 4) == 2) {\n        return v;\n    }\n    return 0;\n}\n").is_empty());
        // another type
        assert!(one("s32 f(u8 *p) {\n    u8 v;\n\n    v = 1;\n    if (*(s32 *)(p + 4) == 2) {\n        return 0;\n    }\n    return 0;\n}\n").is_empty());
    }
}
