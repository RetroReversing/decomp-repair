//! Rust-only repair: a block local that starts as a copy of another (`s32 cy = py;`), read in one arm of a later
//! `if`/`else` that changes neither, written there as the original (`py`), one arm at a time.
//!
//! A 422-instruction N64 sprite-drawing routine (SN GCC 2.7.2, `-G0 -mips3 -O2`) keeps a screen row `cy` that the
//! tiled arm steps down while the untiled arm only draws at it. Copy propagation in 2.7.2 does not replace the copy
//! there, so reading `cy` in the untiled arm keeps it live into that arm and moves the allocation: 960 -> 0 with the
//! rest right, written as `py`. No family offered it: `relay_copy_fold` and `single_local_copy_inline` remove a copy
//! everywhere, which the tiled arm cannot have.
//!
//! The same program: the copy is the local's initializer, neither name is assigned (or has its address taken) between
//! the declaration and the end of the arm, so in that arm the two hold the same value.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_copy_source_reads",
    families: &["arm_copy_source_reads"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_copy_source_reads";
const LIMIT: usize = 6;

type Text = Vec<char>;

/// `name` written in `text`: assigned, stepped or its address taken.
fn written(text: &[char], name: &str) -> bool {
    re(&format!(r"(?<!->)(?<!\.)\b{name}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)|(?&)\s*{name}\b"))
        .search(text, 0)
        .is_some()
}

/// The `{` at `open` is a loop's body: `do {`, `for (..) {`, `while (..) {`.
fn loop_body(clean: &[char], open: usize) -> bool {
    let mut k = open;
    while k > 0 && clean[k - 1].is_whitespace() {
        k -= 1;
    }
    if k >= 2 && clean[k - 2..k] == ['d', 'o'] && (k == 2 || !(clean[k - 3].is_alphanumeric() || clean[k - 3] == '_')) {
        return true;
    }
    if k == 0 || clean[k - 1] != ')' {
        return false;
    }
    // back to the `(` that this `)` closes
    let mut depth = 0i32;
    let mut j = k;
    while j > 0 {
        j -= 1;
        match clean[j] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            _ => {}
        }
    }
    let head: String = clean[..j].iter().collect();
    let head = head.trim_end();
    head.ends_with("for") || head.ends_with("while")
}

/// `clean[from..at]` leaves a loop body open: `at` runs again after what follows it in that loop.
fn inside_loop(clean: &[char], from: usize, at: usize) -> bool {
    let mut stack: Vec<bool> = vec![];
    for k in from..at {
        match clean[k] {
            '{' => stack.push(loop_body(clean, k)),
            '}' => {
                stack.pop();
            }
            _ => {}
        }
    }
    stack.iter().any(|&b| b)
}

/// The `{`..`}` arms of every `if (..) {..} else {..}` that starts in `clean[from..to]`: `(open, close, skip)`, `skip`
/// the span of the `then` arm an `else` arm never runs after (empty for a `then` arm).
fn arms(clean: &[char], from: usize, to: usize) -> Vec<(usize, usize, (usize, usize))> {
    let mut out = vec![];
    for m in finditer(&re(r"\bif\s*\("), clean, from, to) {
        let (_, p) = span(&m, 0);
        let Some(after) = close(clean, p - 1, '(', ')') else { continue };
        let mut k = after;
        while k < to && clean[k].is_whitespace() {
            k += 1;
        }
        if k >= to || clean[k] != '{' {
            continue;
        }
        let Some(then_end) = close(clean, k, '{', '}') else { continue };
        out.push((k, then_end, (k, k)));
        let mut j = then_end;
        while j < to && clean[j].is_whitespace() {
            j += 1;
        }
        let rest: String = clean[j..to.min(j + 4)].iter().collect();
        if rest == "else" {
            let mut q = j + 4;
            while q < to && clean[q].is_whitespace() {
                q += 1;
            }
            if q < to && clean[q] == '{' {
                if let Some(else_end) = close(clean, q, '{', '}') {
                    out.push((q, else_end, (k, then_end)));
                }
            }
        }
    }
    out
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(r"\b(?:s32|u32|int|s16|u16|s8|u8|short|char|unsigned|signed)\s+({IDENT})\s*=\s*({IDENT})\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&decl, clean, part.opening + 1, part.end) {
        let c: String = group(clean, &m, 1).iter().collect();
        let p: String = group(clean, &m, 2).iter().collect();
        if c == p {
            continue;
        }
        let after = span(&m, 0).1;
        // the end of the block the declaration opens into
        let mut depth = 0i32;
        let mut block_end = part.end - 1;
        for (k, &ch) in clean.iter().enumerate().take(part.end).skip(after) {
            match ch {
                '{' => depth += 1,
                '}' => {
                    if depth == 0 {
                        block_end = k;
                        break;
                    }
                    depth -= 1;
                }
                _ => {}
            }
        }
        let word = re(&format!(r"(?<!->)(?<!\.)\b{c}\b"));
        for (open, close_, skip) in arms(clean, after, block_end) {
            let arm = slice(clean, open, close_);
            if word.search(arm, 0).is_none() {
                continue;
            }
            // neither may change from the declaration to the end of the arm, and the arm runs once per declaration
            // (inside a loop, a later write reaches it again by the back edge)
            let before = slice(clean, after, skip.0);
            let rest = slice(clean, skip.1, close_);
            let changed = |n: &str| written(before, n) || written(rest, n);
            if changed(&c) || changed(&p) || inside_loop(clean, after, open) {
                continue;
            }
            let edits: Vec<(usize, usize, Text)> = finditer(&word, clean, open, close_)
                .iter()
                .map(|w| {
                    let (a, b) = span(w, 0);
                    (a, b, cs(&p))
                })
                .collect();
            let candidate = edit(source, &edits);
            if candidate.as_slice() != source && !out.iter().any(|(_, t)| *t == candidate) {
                out.push((cs(FAMILY), candidate));
            }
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
        "arm_copy_source_reads.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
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
    fn reads_the_original_in_the_arm_that_keeps_the_copy() {
        let src = "void f(s32 py, s32 k, s32 h) {\n    s32 cy = py;\n    if (k) {\n        do {\n            g(cy);\n            cy -= 8;\n        } while (--h);\n    } else {\n        g(cy);\n        g(cy - 4);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("    } else {\n        g(py);\n        g(py - 4);\n    }"), "{}", out[0]);
        assert!(out[0].contains("g(cy);\n            cy -= 8;"));
    }

    #[test]
    fn a_change_in_the_then_arm_does_not_reach_the_else_arm() {
        let src = "void f(s32 py, s32 k) {\n    s32 cy = py;\n    if (k) {\n        cy -= 3;\n        g(cy);\n    } else {\n        h(cy);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("cy -= 3;\n        g(cy);") && out[0].contains("h(py);"));
    }

    #[test]
    fn offers_each_arm_when_neither_changes() {
        let src = "void f(s32 py, s32 k) {\n    s32 cy = py;\n    if (k) {\n        g(cy);\n    } else {\n        h(cy);\n    }\n}\n";
        assert_eq!(run(src).len(), 2);
    }

    #[test]
    fn leaves_arms_inside_a_loop_that_changes_the_copy_later() {
        let src = "void f(s32 v, s32 k, s32 h) {\n    s32 cv = v;\n    do {\n        if (k) {\n            g(cv);\n        }\n        cv += 8;\n    } while (--h);\n}\n";
        assert!(run(src).is_empty(), "{:?}", run(src));
    }

    #[test]
    fn leaves_arms_after_a_change_and_fields_of_the_same_name() {
        assert!(run("void f(s32 py, s32 k) {\n    s32 cy = py;\n    py++;\n    if (k) {\n        g(cy);\n    }\n}\n").is_empty());
        assert!(run("void f(s32 py, S *s, s32 k) {\n    s32 cy = py;\n    if (k) {\n        g(s->cy);\n    }\n}\n").is_empty());
    }
}
