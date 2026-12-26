//! adjacent_init_swap.py: two neighbouring initialised locals written in the other order.
//!
//! Constants first (each a register the allocator hands out in turn), then two neighbouring declarations that load and
//! don't name each other: `void *v1 = *(void **) q; void *a0 = *(void **) (q + 0x98);` as `a0` first. In a loop that
//! order decides which address loop.c builds its own pointer from (KMC GCC 2.7.2, a loop over 0xA0-byte cells: 20 -> 20
//! alone, 0 with its members typed, its bound read back and its second cursor folded).
use super::integer_repair_support::{edit, view, IDENT};
use super::line_scan::{lines, words, Line};
use super::pattern_repairs::re;
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "adjacent_init_swap";
const MAX_CHILDREN: usize = 8;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let decl = re(&format!(
        r"^((?:(?:unsigned|signed|struct|const)\s+)*{IDENT}(?:\s+|\s*\*[\s*]*))?({IDENT})\s*=\s*(NULL|0|-?\d+|0[xX][0-9a-fA-F]+)\s*;$"
    ));
    let found = lines(&part, source);
    let mut out = vec![];
    for w in found.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let (Some(a), Some(b)) = (decl.match_at(first.stripped(), 0), decl.match_at(second.stripped(), 0)) else { continue };
        if first.indent() != second.indent() || grp(first.stripped(), &a, 2) == grp(second.stripped(), &b, 2) {
            continue;
        }
        if first.end != second.start {
            continue;
        }
        let mut swapped = second.source.clone();
        swapped.push('\n');
        swapped.extend_from_slice(&first.source);
        swapped.push('\n');
        let t = edit(source, &[(first.start, second.end, swapped)]);
        if t != source {
            out.push((FAMILY.to_string(), t));
        }
        if out.len() >= MAX_CHILDREN {
            break;
        }
    }
    out.extend(loads(source, &found));
    out
}

/// The pairs of declarations initialised with a load, at most `MAX_CHILDREN` of them.
fn loads(source: &[char], found: &[Line]) -> Vec<(String, Text)> {
    // one declarator, no call (a name before a parenthesis), no assignment inside
    let decl = re(&format!(
        r"^(?:(?:unsigned|signed|struct|const)\s+)*{IDENT}(?:\s+|\s*\*[\s*]*)({IDENT})\s*=([^;=,]*(?:\*\s*\(|->|\[)[^;=,]*);$"
    ));
    let call = re(r"\w\s*\(");
    let volatile = re(r"\bvolatile\b");
    let mut out = vec![];
    for w in found.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let (Some(a), Some(b)) = (decl.match_at(first.stripped(), 0), decl.match_at(second.stripped(), 0)) else { continue };
        let (Some(x), Some(left)) = (grp(first.stripped(), &a, 1), grp(first.stripped(), &a, 2)) else { continue };
        let (Some(y), Some(right)) = (grp(second.stripped(), &b, 1), grp(second.stripped(), &b, 2)) else { continue };
        let names = |text: &[char], name: &[char]| words(text).iter().any(|w| w == name);
        if first.end != second.start
            || first.indent() != second.indent()
            || x == y
            || names(left, y)
            || names(right, x)
            || [left, right].iter().any(|t| call.search(t, 0).is_some() || volatile.search(t, 0).is_some())
        {
            continue;
        }
        let mut swapped = second.source.clone();
        swapped.push('\n');
        swapped.extend_from_slice(&first.source);
        swapped.push('\n');
        let t = edit(source, &[(first.start, second.end, swapped)]);
        if t != source {
            out.push((FAMILY.to_string(), t));
        }
        if out.len() >= MAX_CHILDREN {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "adjacent_init_swap.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn neighbouring_loads_are_exchanged() {
        let source = "void f(char *p) {\n    s32 *a = *(s32 **) p;\n    s32 *b = *(s32 **) (p + 8);\n    s32 c = b[1];\n    g(a, c);\n}\n";
        let made = children(source);
        assert_eq!(made.len(), 1); // `c` reads `b`
        assert!(made[0].contains("{\n    s32 *b = *(s32 **) (p + 8);\n    s32 *a = *(s32 **) p;\n    s32 c"));
    }

    #[test]
    fn calls_and_volatile_reads_keep_their_order() {
        assert!(children("void f(S *p) {\n    s32 a = p->x;\n    s32 b = next(p->y);\n}\n").is_empty());
        assert!(children("void f(S *p) {\n    s32 a = p->x;\n    s32 b = *(volatile s32 *) p;\n}\n").is_empty());
    }

    #[test]
    fn constants_come_first() {
        let made = children("void f(S *p) {\n    s32 i = 0;\n    s32 j = 1;\n    s32 a = p->x;\n    s32 b = p->y;\n}\n");
        assert_eq!(made.len(), 2);
        assert!(made[0].contains("s32 j = 1;\n    s32 i = 0;"));
        assert!(made[1].contains("s32 b = p->y;\n    s32 a = p->x;"));
    }
}
