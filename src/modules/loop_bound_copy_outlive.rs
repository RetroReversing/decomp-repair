//! A `for` loop whose bound is a copy of another local (`limit = count; for (k = 0; k < limit; k++) ...`) where the
//! target's pre-test reads the source (`blez $t3`) and only the loop's bottom test reads the copy (`slt ...,$a2`).
//!
//! cse.c `make_regs_eqv` (GCC 2.7.2, SN64 2.7.2) makes the newer register of a copy the canonical one of its quantity
//! when it lives longer than the old one, so the duplicated exit test above the loop is rewritten to the copy. A later
//! mention of the source after the loop (`limit = count;` again, dead and deleted before flow) keeps the source
//! canonical; that alone drops the copy's references (the pre-test no longer names it) below a neighbouring counter's
//! priority, and a `do { } while (0)` around the copy and the loop adds loop-depth weight back. Each step alone scored
//! worse or the same (5 -> 40, 5 -> 90); together exact (an SN64 2.7.2 -O1 grid walker, 92 instructions, 5 -> 0).
//! The trailing copy is scaffolding (a dead store): callers should report it as such.
use super::pattern_repairs::{finditer, group, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_bound_copy_outlive",
    families: &["loop_bound_copy_outlive"],
    needs: &["source", "name"],
    order: 157,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "loop_bound_copy_outlive";
const LIMIT: usize = 6;

/// The index just past the `}` that closes the `{` at `open`, or `None`.
fn close_brace(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate().skip(open) {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

/// The index just past the `)` that closes the `(` at `open`, or `None`.
fn close_paren(text: &[char], open: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in text.iter().enumerate().skip(open) {
        if c == '(' {
            depth += 1;
        } else if c == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(i + 1);
            }
        }
    }
    None
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`: for each `X = Y;` followed by a `for` whose condition compares against `X`, the loop
/// with `X = Y;` repeated after it, alone and with the copy and loop in a `do { } while (0)` (the combination).
pub fn variants(source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let copy = re_m(r"^([ \t]*)([A-Za-z_]\w*)\s*=\s*([A-Za-z_]\w*)\s*;[ \t]*\n[ \t]*for\s*\(");
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&copy, source, 0, source.len()) {
        let (start, end) = span(&m, 0);
        let indent = st(group(source, &m, 1));
        let dest = st(group(source, &m, 2));
        let src = st(group(source, &m, 3));
        if dest == src {
            continue;
        }
        let paren = end - 1;
        let Some(header_end) = close_paren(source, paren) else { continue };
        let header = st(&source[paren..header_end]);
        let parts: Vec<&str> = header[1..header.len() - 1].split(';').collect();
        if parts.len() != 3 {
            continue;
        }
        let cond = parts[1];
        let names_dest = cond
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w == dest);
        let names_src = cond
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|w| w == src);
        if !names_dest || names_src {
            continue;
        }
        // The loop body: a braced block or one statement up to `;`.
        let mut at = header_end;
        while at < source.len() && source[at].is_whitespace() {
            at += 1;
        }
        let body_end = if at < source.len() && source[at] == '{' {
            match close_brace(source, at) {
                Some(e) => e,
                None => continue,
            }
        } else {
            match source[at..].iter().position(|&c| c == ';') {
                Some(p) => at + p + 1,
                None => continue,
            }
        };
        let body = st(&source[at..body_end]);
        // The loop must not assign the bound or its source.
        let assigns = |v: &str| {
            let pat = format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{}\b|\b{}\s*(?:\+\+|--)", v, v, v);
            !finditer(&re_m(&pat), &cs(&body), 0, body.chars().count()).is_empty()
        };
        if assigns(&dest) || assigns(&src) {
            continue;
        }
        let block = st(&source[start..body_end]);
        let lead: String = st(&source[..start]);
        let tail: String = st(&source[body_end..]);
        let again = format!("\n{indent}{dest} = {src};");
        let plain = format!("{lead}{block}{again}{tail}");
        let inner = block.trim_start().to_string();
        let fenced = format!("{lead}{indent}do {{\n{indent}{inner}\n{indent}}} while (0);{again}{tail}");
        out.push((cs(FAMILY), cs(&fenced)));
        out.push((cs(FAMILY), cs(&plain)));
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_copy_outlive.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(void) {\n    s32 i, n, limit;\n    n = D_1;\n    if (D_2) {\n        limit = n;\n        for (i = 0; i < limit; i++) {\n            T[i] = *p;\n        }\n    }\n}\n";

    #[test]
    fn offers_the_fenced_copy_with_a_later_mention() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 2);
        let first = st(&res[0].1);
        assert!(first.contains("do {\n        limit = n;\n        for (i = 0; i < limit; i++) {"), "{first}");
        assert!(first.contains("    } while (0);\n        limit = n;\n    }"), "{first}");
        let second = st(&res[1].1);
        assert!(!second.contains("do {"));
        assert_eq!(second.matches("limit = n;").count(), 2);
    }

    #[test]
    fn skips_loops_that_assign_the_bound_or_test_the_source() {
        let assigns = SRC.replace("T[i] = *p;", "limit--;");
        assert!(variants(&cs(&assigns), &cs("f")).is_empty());
        let names = SRC.replace("i < limit", "i < limit && i < n");
        assert!(variants(&cs(&names), &cs("f")).is_empty());
    }
}
