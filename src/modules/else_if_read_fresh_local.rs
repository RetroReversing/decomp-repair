//! Rust-only repair: the load an `else if` compares, read into a fresh local inside the condition
//! (`else if (*(s32 *) (p + 0x3B0) == K)` -> `else if ((cur = *(s32 *) (p + 0x3B0)) == K)`).
//!
//! SN GCC 2.7.2 (`-O1 -mips3`), a 22-entry loop whose arm ends in an `else if` on a word read through the slot
//! pointer: with the read written inline, cse ties the loaded value to the pseudos of the other arm's identical
//! reads, and local/global allocation then shuffles the registers of the whole loop. Assigning the read to a local of
//! its own (declared once, used nowhere else) gives the load its own pseudo and the rest of the loop keeps its
//! registers: 240 -> 25 on a 276-instruction race-slot setup function. A hypothesis about the cause (the pseudo
//! split is measured; the cse tie is read from the dumps, not proven in the compiler source).
//! Only the left operand of an `==`/`!=` that is a parenthesised dereference is wrapped, one site per child.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, finditer, group, re, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "else_if_read_fresh_local",
    families: &["else_if_read_fresh_local"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const LIMIT: usize = 6;
const LOCAL: &str = "__else_if_read";

fn text(t: &[char]) -> String {
    t.iter().collect()
}

/// The pointee type of a `(*((T *) ...))` or `(*(T *) ...)` read; `s32` when the read has no cast.
fn read_type(read: &str) -> String {
    let t = re(r"^\(\s*\*\s*\(*\s*(?P<t>(?:unsigned\s+|signed\s+)?[A-Za-z_]\w*)\s*\*\s*\)");
    let c: Vec<char> = read.chars().collect();
    match t.search(&c, 0) {
        Some(m) if text(group(&c, &m, 1)) != "void" => text(group(&c, &m, 1)),
        _ => "s32".into(),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    if text(&clean[start..end]).contains(LOCAL) {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    for m in finditer(&re(r"\belse\s+if\s*\("), clean, start, end) {
        let open = m[1].unwrap() - 1;
        let Some(close) = close_paren(clean, open) else { continue };
        let mut a = open + 1;
        while a < close && clean[a].is_whitespace() {
            a += 1;
        }
        // the left operand: a parenthesised group that starts with a dereference
        if clean.get(a) != Some(&'(') {
            continue;
        }
        // `close_paren` gives one past the matching `)`
        let Some(b) = close_paren(clean, a) else { continue };
        if b >= close {
            continue;
        }
        let read = text(&clean[a..b]);
        let inner = read[1..].trim_start();
        if !inner.starts_with('*') || inner.contains(" = ") {
            continue;
        }
        let rest = text(&clean[b..close]);
        let op = rest.trim_start();
        if !(op.starts_with("==") || op.starts_with("!=")) {
            continue;
        }
        let ty = read_type(&read);
        let edits: Vec<Edit> = vec![
            (start, start, cs(&format!("\n  {ty} {LOCAL};"))),
            (a, b, cs(&format!("({LOCAL} = {read})"))),
        ];
        out.push(edit(source, &edits));
        if out.len() >= LIMIT {
            break;
        }
    }
    out.into_iter().filter(|t| t != source).map(|t| (cs("else_if_read_fresh_local"), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_if_read_fresh_local.variants" => {
            let v = variants(&text_of(a[0]), &text_of(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

fn text_of(s: &str) -> Text {
    super::fmt::text(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn an_else_if_read_gets_its_own_local() {
        let src = "void f(char *p, s32 k) {\n  if (k) {\n    g(p);\n  } else if ((*((s32 *) (p + 0x3B0))) == K) {\n    g(p, 1);\n  }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("s32 __else_if_read;"), "{}", out[0]);
        assert!(out[0].contains("else if ((__else_if_read = (*((s32 *) (p + 0x3B0)))) == K)"), "{}", out[0]);
    }

    #[test]
    fn a_non_read_operand_is_left_alone() {
        let src = "void f(s32 a, s32 k) {\n  if (k) {\n    g();\n  } else if ((a + 1) == k) {\n    g();\n  }\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn an_ordering_compare_is_left_alone() {
        let src = "void f(s32 *p, s32 k) {\n  if (k) {\n    g();\n  } else if ((*p) < k) {\n    g();\n  }\n}\n";
        assert!(run(src).is_empty());
    }
}
