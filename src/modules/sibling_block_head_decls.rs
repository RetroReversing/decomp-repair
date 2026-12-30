//! Rust-only repair: the function-scope temporaries that several sibling blocks each set before reading, declared at the
//! head of every block that uses them instead, all at once.
//!
//! ```text
//! s32 h;                                         (gone)
//! s32 t;                                         (gone)
//! s32 a;                                         s32 a;
//! {                                              {
//!     f(p);                                          s32 h;
//!     h = q[0];                                      s32 t;
//!     a = abs(h);                         ->         f(p);
//!     t = p[0] * a / 4096 + 0x1000;                  h = q[0];
//!     ...                                            ...
//! }                                              }
//! { f(p + 16); h = q[1]; t = ...; }              { s32 h; s32 t; f(p + 16); h = q[1]; t = ...; }
//! ```
//!
//! A function-scope local that four blocks each reuse is one pseudo for GCC 2.7.2: its references are summed and it is
//! live across every block, so it outranks the per-block address pseudos for a saved register. Declared in each block it
//! is four short pseudos, numbered where each block begins, and the allocation order of everything around them moves.
//! On a 947-instruction N64 matrix function (SN GCC 2.7.2, `-O2`: four unrolled blocks scaling one 3x3 matrix each) the
//! three shared temporaries (the angle, the scaled term, the raw horizontal) moved into each block together with the
//! sign-bias shift written as `h / 16` took the score from 340 to 210; neither edit helped alone, and moving one local
//! at a time (`function_local_block_decl`, which also needs the block to start with the assignment) changed nothing.
//!
//! Offered for a function-scope `T name;` (one name per line) whose every mention is inside a direct child block of the
//! function body, never `&name`, and whose first mention in each such block is a plain `name =` at that block's own top
//! level, at the start of a statement: every block writes it before reading it, so no value crosses from one block to
//! the next. Each such block gets the declarations it needs at its head, in the function's order. The variants: every
//! eligible name at once (first), then each name alone.

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span, Edit};
use super::{cs, escape, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "sibling_block_head_decls",
    families: &["sibling_block_head_decls"],
    needs: &["source", "name"],
    order: 64,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "sibling_block_head_decls";
const LIMIT: usize = 5;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &str) -> String {
    escape(&cs(t)).iter().collect()
}

/// One eligible local: its declaration line, its declared text (`s32 h` or `T *p`), and the blocks (open brace) it needs.
struct Local {
    decl: (usize, usize),
    declared: String,
    blocks: Vec<usize>,
}

/// The direct child blocks of the body: (open, past close) of every `{` at depth 1.
fn child_blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut k = lo;
    while k < hi {
        if clean[k] == '{' {
            let Some(end) = close(clean, k, '{', '}') else { return vec![] };
            out.push((k, end));
            k = end;
        } else {
            k += 1;
        }
    }
    out
}

/// Whether `at` (inside the block opened at `open`) is at that block's own top level and starts a statement.
fn statement_start(clean: &[char], open: usize, at: usize) -> bool {
    let mut depth = 0i64;
    let mut parens = 0i64;
    for &c in &clean[open + 1..at] {
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            '(' => parens += 1,
            ')' => parens -= 1,
            _ => {}
        }
    }
    if depth != 0 || parens != 0 {
        return false;
    }
    let before = clean[open..at].iter().rev().find(|c| !c.is_whitespace()).copied();
    matches!(before, Some(';') | Some('{') | Some('}'))
}

fn eligible(clean: &[char], lo: usize, hi: usize) -> Vec<Local> {
    let decl_re = re_m(&format!(r"^[ \t]*((?:(?:struct|union|const|volatile|unsigned|signed)\s+)*{IDENT})\s*(\**)\s*({IDENT})\s*;[ \t]*\n"));
    let blocks = child_blocks(clean, lo, hi);
    let mut out = vec![];
    for m in finditer(&decl_re, clean, lo, hi) {
        let (a, b) = span(&m, 0);
        // a declaration of the function body itself, not of a block inside it
        if blocks.iter().any(|&(o, e)| o < a && a < e) {
            continue;
        }
        let ty = s(group(clean, &m, 1));
        if matches!(ty.as_str(), "return" | "goto" | "else" | "case" | "break" | "continue" | "typedef" | "static" | "extern") {
            continue;
        }
        let (stars, var) = (s(group(clean, &m, 2)), s(group(clean, &m, 3)));
        let v = esc(&var);
        let mention = re(&format!(r"(?<![\w.>]){v}\b"));
        let hits: Vec<usize> = finditer(&mention, clean, lo, hi).iter().map(|m| span(m, 0).0).filter(|&p| p < a || p >= b).collect();
        if hits.is_empty() {
            continue;
        }
        let address = re(&format!(r"(?&)\s*{v}\b"));
        if !finditer(&address, clean, lo, hi).is_empty() {
            continue;
        }
        let owner = |p: usize| blocks.iter().position(|&(o, e)| o < p && p < e);
        if hits.iter().any(|&p| owner(p).is_none()) {
            continue;
        }
        let assign = re(&format!(r"{v}\s*=(?!=)"));
        let mut used: Vec<usize> = vec![];
        let mut ok = true;
        for (i, &(open, _)) in blocks.iter().enumerate() {
            let Some(&first) = hits.iter().filter(|&&p| owner(p) == Some(i)).min() else { continue };
            if assign.match_at(clean, first).is_none() || !statement_start(clean, open, first) {
                ok = false;
                break;
            }
            // a block that declares the name itself keeps its own declaration
            used.push(open);
        }
        // a goto from outside into a block reads the block's own copy, which nothing set
        let entered = blocks.iter().filter(|b| used.contains(&b.0)).any(|&(open, end)| {
            let label = re(r"(?<=[;{}])\s*(?!(?:case|default)\b)([A-Za-z_]\w*)\s*:(?!:)");
            // a label before the block's first mention leads to the assignment there
            let first = hits.iter().copied().find(|&p| open < p && p < end).unwrap_or(end);
            finditer(&label, clean, first, end).iter().any(|l| {
                let jump = re(&format!(r"\bgoto\s+{}\s*;", s(group(clean, l, 1))));
                finditer(&jump, clean, lo, hi).iter().any(|j| !(open < j[0].unwrap() && j[0].unwrap() < end))
            })
        });
        if !ok || used.len() < 2 || entered {
            continue;
        }
        let declared = if stars.is_empty() { format!("{ty} {var}") } else { format!("{ty} {stars}{var}") };
        out.push(Local { decl: (a, b), declared, blocks: used });
    }
    out
}

/// The text with `chosen` declared in their blocks and gone from the function's top.
fn rewrite(source: &[char], clean: &[char], chosen: &[&Local]) -> Text {
    let mut edits: Vec<Edit> = chosen.iter().map(|l| (l.decl.0, l.decl.1, vec![])).collect();
    let mut opens: Vec<usize> = chosen.iter().flat_map(|l| l.blocks.iter().copied()).collect();
    opens.sort_unstable();
    opens.dedup();
    for open in opens {
        let names: Vec<&str> = chosen.iter().filter(|l| l.blocks.contains(&open)).map(|l| l.declared.as_str()).collect();
        // indentation of the block's first statement when it starts on its own line, else one line
        let after = &clean[open + 1..];
        let newline = after.iter().position(|c| !c.is_whitespace()).map(|k| after[..k].contains(&'\n')).unwrap_or(false);
        let text = if newline {
            let line_start = open + 1 + after.iter().position(|&c| c == '\n').unwrap() + 1;
            let indent: String = clean[line_start..].iter().take_while(|c| **c == ' ' || **c == '\t').collect();
            names.iter().map(|d| format!("\n{indent}{d};")).collect::<String>()
        } else {
            names.iter().map(|d| format!(" {d};")).collect::<String>()
        };
        edits.push((open + 1, open + 1, cs(&text)));
    }
    edit(source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end.saturating_sub(1));
    let locals = eligible(clean, lo, hi);
    if locals.is_empty() {
        return vec![];
    }
    let mut out: Vec<Text> = vec![];
    let all: Vec<&Local> = locals.iter().collect();
    out.push(rewrite(source, clean, &all));
    if locals.len() > 1 {
        for l in &locals {
            out.push(rewrite(source, clean, &[l]));
        }
    }
    let mut seen: Vec<Text> = vec![];
    out.into_iter()
        .filter(|t| t.as_slice() != source && !seen.contains(t) && {
            seen.push(t.clone());
            true
        })
        .take(LIMIT)
        .map(|t| (cs(FAMILY), t))
        .collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sibling_block_head_decls.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s16 *p, s16 *q) {\n    s32 h;\n    s32 t;\n    s32 a;\n    {\n        g(p);\n        h = q[0];\n        a = h < 0 ? -h : h;\n        t = p[0] * a / 4096 + 0x1000;\n        p[0] = t - a;\n    }\n    {\n        g(p + 16);\n        h = q[1];\n        a = h < 0 ? -h : h;\n        t = p[16] * a / 4096 + 0x1000;\n        p[16] = t - a;\n    }\n    p[32] = a;\n}\n";

    #[test]
    fn declares_every_block_temporary_at_each_block_head() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3, "{res:?}");
        let t = s(&res[0].1);
        assert!(!t.contains("    s32 h;\n    s32 t;\n    s32 a;") && t.contains("    s32 a;\n    {"), "{t}");
        assert_eq!(t.matches("    {\n        s32 h;\n        s32 t;\n        g(p").count(), 2, "{t}");
        // `a` is read after the blocks: it stays where it is
        assert!(!t.contains("s32 a;\n        g("), "{t}");
        // each name alone
        let one = s(&res[1].1);
        assert!(one.contains("    s32 t;\n    s32 a;\n    {\n        s32 h;\n        g(p);"), "{one}");
    }

    #[test]
    fn keeps_a_value_that_flows_from_one_block_to_the_next() {
        let src = SRC.replace("        g(p + 16);\n        h = q[1];\n", "        g(p + h);\n        h = q[1];\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(!res.is_empty() && res.iter().all(|(_, t)| !s(t).contains("        s32 h;")), "{res:?}");
    }

    #[test]
    fn leaves_a_value_a_goto_carries_into_a_block() {
        let src = SRC.replace("        h = q[0];\n", "        h = q[0];\n        goto in;\n").replace("        h = q[1];\n", "        h = q[1];\nin:\n");
        let res = variants(&cs(&src), &cs("f"));
        assert!(res.iter().all(|(_, t)| !s(t).contains("        s32 h;")), "{res:?}");
    }

    #[test]
    fn leaves_a_conditional_first_write_and_an_address_taken_local() {
        let cond = SRC.replace("        h = q[0];\n", "        if (p) h = q[0];\n");
        assert!(variants(&cs(&cond), &cs("f")).iter().all(|(_, t)| !s(t).contains("        s32 h;")));
        let addr = SRC.replace("        g(p);\n", "        g(&t);\n");
        assert!(variants(&cs(&addr), &cs("f")).iter().all(|(_, t)| !s(t).contains("        s32 t;")));
    }

    #[test]
    fn one_line_blocks_get_their_declarations_on_the_same_line() {
        let src = "void f(void) {\n    s32 t;\n    { t = a(); b(t); }\n    { c(); t = d(); e(t); }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("{ s32 t; t = a(); b(t); }") && t.contains("{ s32 t; c(); t = d(); e(t); }"), "{t}");
    }
}
