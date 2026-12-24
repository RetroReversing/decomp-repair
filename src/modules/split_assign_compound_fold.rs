//! A value m2c built in two statements, `x = E; x -= e;` (often with the first one fenced: `{ x = E; }` or
//! `do { x = E; } while (0);`), written as the one assignment the game had: `x = (E) - e;`.
//!
//! An N64 heap allocator built by SN GCC 2.8.1 rounds a block address up to an alignment boundary with
//! `a = ((a + size) & mask) - size;`. m2c split it into `{ a = (t & mask); } a -= size;`, and with the split
//! the compiler computes the masked value straight into `a`'s register (`and $a2,$a0,$s1; subu $a2,$a2,$s3`)
//! where the target uses a scratch (`and $v0,$a0,$s1; subu $a2,$v0,$s3`): 110 -> 0 once folded, after
//! `goto_backward_loop` had made m2c's goto loop a `while`. No other family joins the two statements
//! (`allocation_lever` only spells the compound out as `x = x - (e)`).
//!
//! Only `+ - * & | ^ <<` fold: they give the same low bits whatever the width of `x`, so the fold is the same
//! program even when `x` is narrower than `E`. `>>`, `/` and `%` are left alone, and so are a first statement that a
//! test or a loop decides (`if (v & 0x10000) v = 0; v += base;`: folded, the add would run only with it), and a pointer,
//! whose step is scaled by its own type and not by `E`'s.
use super::csource::blank;
use super::goto_structure_repairs;
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};
use crate::pyre::Regex;
use std::sync::OnceLock;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "split_assign_compound_fold",
    families: &["split_assign_compound_fold"],
    needs: &["source", "name"],
    order: 158,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "split_assign_compound_fold";
const LIMIT: usize = 6;

fn re_pair() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    // 1 open (`{` or `do {`), 2 x, 3 rhs, 4 close, 5 gap, 6 y, 7 op, 8 e
    R.get_or_init(|| {
        re(&format!(
            r"(?<=[;{{}}:)\s])(do\s*\{{\s*|\{{\s*)?({IDENT})\s*=(?!=)\s*([^;{{}}]+);(\s*\}}(?:\s*while\s*\(\s*0\s*\)\s*;)?)?(\s*)({IDENT})\s*(<<|[-+*&|^])=\s*([^;{{}}]+);"
        ))
    })
}

fn word_in(word: &str, text: &str) -> bool {
    let b = text.as_bytes();
    let mut from = 0;
    while let Some(i) = text[from..].find(word) {
        let at = from + i;
        let end = at + word.len();
        let before = at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_');
        let after = end >= b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_');
        if before && after {
            return true;
        }
        from = end;
    }
    false
}

/// Whether a statement starting at `at` always runs with the one after it: what stands before it ends a statement or opens
/// a block, rather than being an `if (...)`, a loop's head, `else` or `do`.
fn unconditional(clean: &[char], at: usize) -> bool {
    clean[..at].iter().rev().find(|c| !c.is_whitespace()).is_some_and(|c| ";{}:".contains(*c))
}

/// Whether `x` is declared a pointer somewhere above `at` (a product `a * x;` reads the same, and only costs a child).
fn pointer(clean: &[char], at: usize, x: &str) -> bool {
    re(&format!(r"\w\s*\*+\s*(?:const\s+)?{x}\s*[;,=)]")).search(&clean[..at], 0).is_some()
}

fn fold_at(source: &[char], clean: &[char], m: &[Option<usize>]) -> Option<(usize, usize, String)> {
    let x: String = group(source, m, 2).iter().collect();
    let y: String = group(source, m, 6).iter().collect();
    if x != y {
        return None;
    }
    let open: Option<String> = m[2].map(|_| group(source, m, 1).iter().collect());
    let close: Option<String> = m[8].map(|_| group(source, m, 4).iter().collect());
    // An opening brace with no closing one before the update belongs to an enclosing block: keep it.
    let open = if close.is_none() { None } else { open };
    match (&open, &close) {
        (None, None) => {}
        (Some(o), Some(c)) => {
            if o.starts_with("do") != c.contains("while") {
                return None;
            }
        }
        _ => return None,
    }
    let rhs: String = group(source, m, 3).iter().collect::<String>().trim().to_string();
    let op: String = group(source, m, 7).iter().collect();
    let e: String = group(source, m, 8).iter().collect::<String>().trim().to_string();
    if word_in(&x, &e) || rhs.contains("++") || rhs.contains("--") || rhs.contains(',') {
        return None;
    }
    let (start, _) = span(m, if open.is_some() { 1 } else { 2 });
    if !unconditional(clean, start) || pointer(clean, start, &x) {
        return None;
    }
    let atom = re(r"(?:\w+|\w+\s*\([^()]*\))\Z").match_at(&cs(&e), 0).is_some();
    let e = if atom { e } else { format!("({e})") };
    let end = m[1].unwrap();
    Some((start, end, format!("{x} = ({rhs}) {op} {e};")))
}

/// The folds of `source` (one child per site, then every site at once), and the same folds made after each
/// `goto_backward_loop` child of `goto_structure_repairs`: in the allocator the fold alone is worse (480 -> 600)
/// and only pays off once m2c's goto loop is a `while`, so both steps go in as one combined child too.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut out = folds(source);
    for (family, looped) in goto_structure_repairs::variants(source, name).into_iter().take(LIMIT) {
        if family.iter().collect::<String>() != "goto_backward_loop" {
            continue;
        }
        for (_, both) in folds(&looped) {
            if !out.iter().any(|(_, t)| *t == both) {
                out.push((cs(FAMILY), both));
            }
        }
    }
    out
}

fn folds(source: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let src: String = source.iter().collect();
    if !src.contains("=") {
        return vec![];
    }
    let clean = blank(source);
    let mut edits: Vec<(usize, usize, String)> = vec![];
    for m in finditer(re_pair(), source, 0, source.len()) {
        if let Some(edit) = fold_at(source, &clean, &m) {
            edits.push(edit);
        }
    }
    let apply = |chosen: &[&(usize, usize, String)]| -> Vec<char> {
        let mut text = source.to_vec();
        for (s, e, r) in chosen.iter().rev() {
            text.splice(*s..*e, r.chars());
        }
        text
    };
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for edit in edits.iter().take(LIMIT) {
        out.push((cs(FAMILY), apply(&[edit])));
    }
    if edits.len() > 1 {
        let all: Vec<&(usize, usize, String)> = edits.iter().collect();
        out.push((cs(FAMILY), apply(&all)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_assign_compound_fold.variants" => {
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
    fn folds_fenced_mask_then_subtract() {
        let src = "u32 f(u32 a, s32 n, s32 m) {\n    if (a) {\n        { a = (a & m); }\n        a -= n;\n    }\n    return a;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("a = ((a & m)) - n;"), "{}", out[0]);
        assert!(!out[0].contains("a -= n"));
    }

    #[test]
    fn folds_do_while_fence_and_plain_pair() {
        let out = run("s32 f(s32 b) { s32 a; do { a = b & 3; } while (0); a += 4; return a; }");
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("a = (b & 3) + 4;"), "{}", out[0]);
        let out = run("s32 f(s32 b) { s32 a; a = b * 3; a <<= 2; return a; }");
        assert!(out[0].contains("a = (b * 3) << 2;"), "{}", out[0]);
    }

    #[test]
    fn folds_after_the_goto_loop_as_one_child() {
        let src = "u32 f(s32 *p, s32 n, s32 m) {\n    u32 a;\n    a = 0;\n    if (p[1] != 0) {\nloop_2:\n        a = p[0];\n        { a = (a & m); }\n        a -= n;\n        if (a < (u32) n) {\n            p = (s32 *) p[1];\n            if (p[1] == 0) {\n                goto block_8;\n            }\n            goto loop_2;\n        }\n        return a;\n    }\nblock_8:\n    return 0;\n}\n";
        let out = run(src);
        assert!(out.len() >= 2, "{:?}", out);
        assert!(out.iter().any(|t| !t.contains("goto loop_2") && t.contains("a = ((a & m)) - n;")), "{:?}", out);
    }

    #[test]
    fn a_conditional_first_statement_is_not_folded() {
        // A handle resolve's never-true bit test: folded, the base was added only when the test held.
        for first in ["if (v & 0x10000) v = 0;", "if (v & 0x10000) { v = 0; }", "if (c) g(); else v = 0;", "while (c--) v = 0;", "if (c) do { v = 0; } while (0);"] {
            let src = format!("u32 h(u32 v, u32 base, s32 c) {{\n    {first}\n    v += base;\n    return v;\n}}\nu32 f(u32 v) {{ return h(v, 1, 0); }}\n");
            assert!(run(&src).is_empty(), "{first}: {:?}", run(&src));
        }
        assert_eq!(run("u32 f(u32 v, s32 c) { if (c) { v = 0; v += c; } return v; }").len(), 1);
    }

    #[test]
    fn the_operand_keeps_its_own_grouping_and_a_pointer_its_scale() {
        let out = run("s32 f(s32 b, s32 c) { s32 a; a = b; a -= b - c; return a; }");
        assert!(out[0].contains("a = (b) - (b - c);"), "{}", out[0]);
        assert!(run("u16 *f(u8 *b) { u16 *p; p = (u16 *)b; p += 4; return p; }").is_empty());
    }

    #[test]
    fn leaves_other_shapes() {
        assert!(run("s32 f(s32 b) { s32 a; a = b; a >>= 2; return a; }").is_empty());
        assert!(run("s32 f(s32 b) { s32 a, c; a = b; c -= 2; return a; }").is_empty());
        assert!(run("s32 f(s32 b) { s32 a; a = b; a -= a; return a; }").is_empty());
        let out = run("s32 f(s32 b) { s32 a; { a = b; a -= 1; } return a; }");
        assert!(out[0].contains("{ a = (b) - 1; }"), "{}", out[0]);
    }
}
