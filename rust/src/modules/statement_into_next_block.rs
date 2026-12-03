//! Rust-only repair: a plain assignment to a local moved across a block boundary, into the `if (...) {` block that
//! follows it, at each place in that block's leading run of simple statements.
//!
//! `t0 = 0; if (n < LIMIT) { t3 = 0; t2 = 4; t1 = 2; ... }` sets `t0` on both paths, so its pseudo is born before
//! the branch and cse makes the later zeroes copies of it; inside the block (`... t1 = 2; t0 = 0; ...`) it is born
//! in the block's own run of constants, and the allocator and the first scheduler see a shorter life. A
//! 2,500-instruction N64 particle and display-list builder (SN GCC 2.8.1 `-O2 -mfp32`): the two triangle-loop
//! counters went into the target's registers (-15 together with the same move in its second loop). The move is
//! faithful when nothing reads the local after the block before assigning it again: the child is only offered then.
//! (Why the allocator ties break that way is inferred from the dumps, not checked in the compiler source.)
use super::body_line_support::{assigns, body, delta, find_ident, has_ident, indent, is_ident, plain_assignment, Body};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "statement_into_next_block",
    families: &["statement_into_next_block"],
    needs: &["source", "name"],
    order: 94,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "statement_into_next_block";
const LIMIT: usize = 48;
/// At most this many places inside the block's leading run.
const PLACES: usize = 6;
type Text = Vec<char>;

fn simple(line: &str) -> bool {
    let t = line.trim();
    t.ends_with(';')
        && !t.contains('{')
        && !t.contains('}')
        && t.contains('=')
        && !t.starts_with("return")
        && !t.starts_with("goto")
        && !t.starts_with("if")
        && !t.starts_with("case")
}

/// The local's first mention after line `from` (to the end of the body) is an assignment that does not read it, or
/// there is none.
fn dead_after(b: &Body, from: usize, v: &str) -> bool {
    for line in &b.lines[from..b.last] {
        if !has_ident(line, v) {
            continue;
        }
        let Some(value) = plain_assignment(line, v) else { return false };
        return !has_ident(value, v) && find_ident(line, v).len() == 1;
    }
    true
}

/// Declared as a local in the function body (`T v;` among its lines).
fn local(b: &Body, v: &str) -> bool {
    b.lines[b.first..b.last].iter().any(|l| {
        let t = l.trim();
        t.ends_with(';') && !t.contains('=') && !t.contains('(') && t.split_whitespace().count() >= 2 && {
            let name = t.trim_end_matches(';').rsplit(|c: char| c == ' ' || c == '*').next().unwrap_or("");
            name == v
        }
    })
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(b) = body(source, name) else { return vec![] };
    let mut out = vec![];
    for i in b.first..b.last.saturating_sub(1) {
        let line = &b.lines[i];
        if !simple(line) {
            continue;
        }
        let t = line.trim();
        let Some((lhs, _)) = t.split_once('=') else { continue };
        let v = lhs.trim();
        if !is_ident(v) || plain_assignment(line, v).is_none() || !local(&b, v) {
            continue;
        }
        let j = i + 1;
        let opener = b.lines[j].trim();
        if !(opener.starts_with("if (") || opener.starts_with("if(")) || !opener.ends_with('{') || delta(opener) != 1 || has_ident(opener, v) {
            continue;
        }
        // The block's closing line.
        let mut depth = 1;
        let mut close = None;
        for (k, l) in b.lines.iter().enumerate().take(b.last).skip(j + 1) {
            depth += delta(l);
            if depth <= 0 {
                close = Some(k);
                break;
            }
        }
        let Some(c) = close else { continue };
        if b.lines[c].trim() != "}" || !dead_after(&b, c + 1, v) {
            continue;
        }
        // Places: before each line of the block's leading run of simple statements that don't mention the local,
        // and after the run.
        let mut places = vec![j + 1];
        let mut k = j + 1;
        while k < c && simple(&b.lines[k]) && !has_ident(&b.lines[k], v) && !assigns(&b.lines[k], v) && places.len() < PLACES {
            k += 1;
            places.push(k);
        }
        let inner = b.lines.get(j + 1).map(|l| indent(l)).filter(|s| s.len() > indent(&b.lines[j]).len());
        let inner = inner.unwrap_or_else(|| format!("{}    ", indent(&b.lines[j])));
        for p in places {
            let mut lines = b.lines.clone();
            lines.insert(p, format!("{inner}{t}"));
            lines.remove(i);
            out.push((cs(FAMILY), Body::join(&lines)));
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
        "statement_into_next_block.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(t: &[char]) -> String {
        t.iter().collect()
    }

    #[test]
    fn moves_the_zero_into_the_block_after_its_constants() {
        let src = "void f(u32 n) {\n    s32 a;\n    s32 b;\n    s32 c;\n    n = g();\n    c = 0;\n    if (n < 9U) {\n        a = 0;\n        b = 4;\n        h(a, b, c);\n    }\n    g();\n}\n";
        let res: Vec<String> = variants(&cs(src), &cs("f")).iter().map(|(_, t)| s(t)).collect();
        assert!(res.contains(&"void f(u32 n) {\n    s32 a;\n    s32 b;\n    s32 c;\n    n = g();\n    if (n < 9U) {\n        a = 0;\n        b = 4;\n        c = 0;\n        h(a, b, c);\n    }\n    g();\n}\n".to_string()), "{res:?}");
        assert_eq!(res.len(), 3, "{res:?}");
    }

    #[test]
    fn keeps_a_local_read_after_the_block() {
        let src = "void f(u32 n) {\n    s32 c;\n    c = 0;\n    if (n < 9U) {\n        c = 2;\n    }\n    g(c);\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
        let src = "void f(u32 n) {\n    s32 c;\n    c = 0;\n    if (c < 9U) {\n        g(c);\n    }\n}\n";
        assert!(variants(&cs(src), &cs("f")).is_empty());
    }
}
