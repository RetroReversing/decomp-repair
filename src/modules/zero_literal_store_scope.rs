//! A float zero stored inside a loop (`s->f = 0.0f;`), wrapped in one (or two) one-shot scopes.
//!
//! Why: loop.c hoists every float literal a loop reads into a pseudo of its own, and global.c then orders those
//! pseudos by `floor_log2(refs) * refs / live_length`, truncated to an integer. Two hoisted constants live across the
//! same loop have almost the same live length, so the same number of references ties them, and the tie goes to the
//! lower pseudo: the literal the source happens to read first. A one-shot `do { } while (0)` raises the loop depth
//! flow.c weighs a reference by, so one store of the zero inside it is one more reference and the zero wins the tie.
//! A 745-instruction N64 script interpreter (SN GCC 2.8.1, `-O2 -mfp64`) kept `0.0f` and `10.0f` hoisted over its
//! command loop: both had 11 references, `10.0f` was read first and took `$f22`, the game's code has the zero there.
//! `do { s->f40 = 0.0f; } while (0);` fixed all 12 register rows; a scope around the whole test that holds the store
//! (two zero references) overshot and the zero outranked a third constant too, so the scope is one statement.
//! `literal_weight_depth` wraps nonzero literals two or three deep; this one is the zero's single store.
use super::integer_repair_support::{edit, view};
use super::literal_weight_depth::loops;
use super::pattern_repairs::{finditer, re, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
pub const FAMILY: &str = "zero_literal_store_scope";
pub const LIMIT: usize = 16;
pub const DEPTHS: [usize; 2] = [1, 2];
/// A float literal that is not zero: another constant the loop hoists, which the zero can tie with.
const NONZERO: &str = r"(?<![\w.])(?:0*[1-9]\d*\.\d*|\d*\.\d*[1-9]\d*)(?:[eE][-+]?\d+)?[fF]?(?![\w.])";
/// `lvalue = 0.0f;` with the zero written as a float literal (`0.0f`, `0.f`, `.0`, `0.0`).
const STORE: &str = r"(?<![\w.>\])])([A-Za-z_][\w.\[\]>\- ]*?)\s*=\s*(?:0+\.0*|\.0+)[fF]?\s*;";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "zero_literal_store_scope",
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 91,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

/// `variants(source, name)`: each zero store inside a loop, wrapped one and then two scopes deep.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let spans = loops(&part);
    if spans.is_empty() {
        return vec![];
    }
    let clean = &part.clean;
    let inside = |a: usize, b: usize| spans.iter().any(|&(s, e)| s < a && b < e);
    // Without another literal in a loop there is no tie for the zero to win.
    if !finditer(&re(NONZERO), clean, part.opening, part.end).iter().any(|m| inside(m[0].unwrap(), m[1].unwrap())) {
        return vec![];
    }
    let mut picked: Vec<(usize, usize)> = vec![];
    for m in finditer(&re(STORE), clean, part.opening + 1, part.end) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        let lhs_end = m[3].unwrap();
        // `x -= 0.0f`, `x <= 0.0f;` and the like are no stores of a zero.
        if lhs_end > 0 && "!<>=+-*/%&|^".contains(clean[lhs_end - 1]) {
            continue;
        }
        if !inside(start, end) {
            continue;
        }
        // A statement starts after `;`, `{`, `}`, `:`, a condition's `)` or `else`.
        let before: String = slice(clean, part.opening, start).iter().collect();
        let before = before.trim_end();
        let starts = before.ends_with([';', '{', '}', ':', ')']) || before.ends_with("else");
        // Already the only statement of a one-shot scope: wrapping it again is the two-deep child.
        if !starts || before.ends_with("do {") || before.ends_with("do{") {
            continue;
        }
        picked.push((start, end));
    }
    let mut result = vec![];
    for depth in DEPTHS {
        for &(start, end) in &picked {
            let mut wrapped = cs(&"do { ".repeat(depth));
            wrapped.extend_from_slice(&source[start..end]);
            wrapped.extend(cs(&" } while (0);".repeat(depth)));
            let e: Vec<Edit> = vec![(start, end, wrapped)];
            result.push((cs(FAMILY), edit(source, &e)));
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "zero_literal_store_scope.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    const LOOP: &str = "void f(S *s, f32 *v) {\n    for (;;) {\n        v[0] = v[1] * 10.0f;\n        if (s->d != 0.0f && v[2] < s->d) {\n            s->flag = 1;\n            s->d = 0.0f;\n        }\n        if (s->n == 0) break;\n    }\n}\n";

    #[test]
    fn wraps_the_zero_store_one_then_two_deep() {
        let out = run(LOOP);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("            do { s->d = 0.0f; } while (0);\n"));
        assert!(out[1].contains("do { do { s->d = 0.0f; } while (0); } while (0);"));
        // The compare with the zero is left alone.
        assert!(out[0].contains("if (s->d != 0.0f && v[2] < s->d)"));
    }

    #[test]
    fn needs_a_loop_and_another_literal_in_it() {
        assert!(run("void f(S *s) {\n    s->d = 0.0f;\n    s->e = 2.0f;\n}\n").is_empty());
        assert!(run("void f(S *s) {\n    while (s->n) {\n        s->d = 0.0f;\n        s->n--;\n    }\n}\n").is_empty());
    }

    #[test]
    fn skips_compound_assignments_and_wrapped_stores() {
        let src = "void f(S *s) {\n    while (s->n) {\n        s->e = s->e * 2.5f;\n        s->a -= 0.0f;\n        do { s->d = 0.0f; } while (0);\n        s->n--;\n    }\n}\n";
        assert!(run(src).is_empty());
    }

    #[test]
    fn wraps_a_store_that_is_an_if_body() {
        let src = "void f(S *s) {\n    while (s->n) {\n        s->e = s->e * 2.5f;\n        if (s->e > 9.0f) s->d = 0.0f;\n        s->n--;\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("if (s->e > 9.0f) do { s->d = 0.0f; } while (0);"));
    }
}
