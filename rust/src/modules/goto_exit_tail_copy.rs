//! Rust-only repair: m2c's `goto` into a tail that ends the function, written as that arm's own copy of the tail.
//!
//! In a long `void` function built as one `if`/`else if` chain of handlers (each arm ends the function), the
//! compiler's cross-jumping (jump2, after register allocation) merges arms that end with the same instructions, and
//! m2c then prints one copy under a label and `goto`s to it from the other arms. Written once in the source, the
//! shared tail is laid out where m2c put it and every arm reaches it with a jump, so the blocks before it lose the
//! values they held and the cross-jump lands at other instructions. In the source each arm had its own tail (often a
//! store or a call and the end of the function). A 5,820-instruction menu handler (SN64 GCC 2.8.1, `-O2`) went
//! 46055 -> 42460 from three such copies (`D_80072968 = 1;`, `sMenuSelection = 1;`, a `loadGameFromPak` test);
//! other copies of the same kind scored worse there, so each `goto` is offered on its own as well as all together.
//!
//! The copy is only offered when it keeps the program: the labelled run (from the label to the end of its block)
//! has no labels other than ones stacked on the same spot, no `goto`, `case`, `default`, `break` or `continue`, and
//! either ends with a `return` or falls, past only the ends of `if`/`else` arms, to the end of a `void` function.
//! The copy then ends with `return;` (unless it already returns). The label is dropped once no `goto` names it.
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::{close_of, landing, skip_ws};
use super::pattern_repairs::{finditer, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_exit_tail_copy",
    families: &["goto_exit_tail_copy"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_exit_tail_copy";
const MAX_BODY: usize = 1500;
const MAX_SINGLE: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

/// The `}` that closes the innermost block containing `at`.
fn block_close(clean: &[char], at: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (i, &c) in clean.iter().enumerate().take(end).skip(at) {
        match c {
            '{' => depth += 1,
            '}' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

pub(super) struct Tail {
    pub(super) label: String,
    pub(super) span: (usize, usize),
    /// the labelled run itself, from after the label(s) to the `}` that closes its block
    pub(super) run: (usize, usize),
    pub(super) body: String,
}

pub(super) fn tails(source: &[char], clean: &[char], opening: usize, end: usize, is_void: bool) -> Vec<Tail> {
    let Some(fclose) = (opening..end).rev().find(|&i| clean[i] == '}') else { return vec![] };
    let label_re = re(r"(?m)^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)");
    let mut out = vec![];
    for m in finditer(&label_re, clean, opening + 1, fclose) {
        let (ls, le) = (m[2].unwrap(), m[3].unwrap());
        let label = s(&clean[ls..le]);
        if label == "default" || label == "case" {
            continue;
        }
        let colon = m[1].unwrap();
        // the run starts after this label and any labels stacked right after it
        let mut start = colon;
        loop {
            let j = skip_ws(clean, start);
            let stacked = re(r"\A([A-Za-z_]\w*)[ \t]*:(?!:)").search(&clean[j..fclose], 0);
            match stacked {
                Some(g) if !matches!(s(&clean[j + g[2].unwrap()..j + g[3].unwrap()]).as_str(), "default" | "case") => {
                    start = j + g[1].unwrap();
                }
                _ => break,
            }
        }
        let Some(close) = block_close(clean, start, fclose + 1) else { continue };
        if close <= start {
            continue;
        }
        let run = s(&clean[start..close]);
        if run.trim().is_empty() || run.len() > MAX_BODY {
            continue;
        }
        if re(r"\bgoto\b|\bcase\b|\bdefault\b|\bbreak\b|\bcontinue\b|(?m)^[ \t]*[A-Za-z_]\w*[ \t]*:(?!:)").search(&cs(&run), 0).is_some() {
            continue;
        }
        let returns = re(r"\breturn\b[^;{}]*;\s*\Z").search(&cs(&run), 0).is_some();
        if !returns {
            if !is_void || landing(clean, close, fclose + 1) != Some(fclose) {
                continue;
            }
        }
        let mut body = s(&source[start..close]).trim().to_string();
        if !returns {
            body.push_str(" return;");
        }
        out.push(Tail { label, span: (ls, colon), run: (start, close), body });
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sig_from = part.opening.saturating_sub(400);
    let is_void = re(&format!(r"\bvoid\s+{}\s*\(", s(name))).search(&clean[sig_from..part.opening], 0).is_some();
    let mut out: Vec<(Text, Text)> = vec![];
    let mut every = vec![];
    for t in tails(source, clean, part.opening, part.end, is_void) {
        let goto_re = re(&format!(r"\bgoto\s+{}\s*;", t.label));
        let gotos: Vec<(usize, usize)> = finditer(&goto_re, clean, part.opening, part.end)
            .iter()
            .map(|g| (g[0].unwrap(), g[1].unwrap()))
            .collect();
        if gotos.is_empty() {
            continue;
        }
        let copy = cs(&format!("{{ {} }}", t.body));
        let mut all: Vec<(usize, usize, Text)> = gotos.iter().map(|&(a, b)| (a, b, copy.clone())).collect();
        all.push((t.span.0, t.span.1 + 1, vec![]));
        every.extend(all.iter().cloned());
        let cand = edit(source, &all);
        if cand != source {
            out.push((cs(FAMILY), cand));
        }
        if gotos.len() > 1 {
            for &(a, b) in gotos.iter().take(MAX_SINGLE) {
                let cand = edit(source, &[(a, b, copy.clone())]);
                if cand != source {
                    out.push((cs(FAMILY), cand));
                }
            }
        }
    }
    if out.len() > 1 {
        let cand = edit(source, &every);
        if cand != source && !out.iter().any(|(_, t)| *t == cand) {
            out.push((cs(FAMILY), cand));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_exit_tail_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 k) {\n    if (k == 1) {\n        if (g() != 0) {\n            goto block_9;\n        }\n        h(1);\n    } else if (k == 2) {\n        if (g() == 0) {\nblock_9:\n            D_1 = 1;\n            h(2);\n        }\n    }\n}\n";

    #[test]
    fn copies_a_tail_that_ends_the_function() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(!t.contains("goto"), "{t}");
        assert!(!t.contains("block_9:"), "{t}");
        assert!(t.contains("{ D_1 = 1;\n            h(2); return; }"), "{t}");
        assert_eq!(t.matches("h(2);").count(), 2, "{t}");
    }

    #[test]
    fn leaves_a_tail_followed_by_more_code() {
        let src = SRC.replace("    }\n}\n", "    }\n    h(3);\n}\n");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
    }

    #[test]
    fn keeps_a_tail_that_returns_in_a_value_function() {
        let src = "s32 f(s32 k) {\n    if (k == 1) {\n        goto block_3;\n    }\n    h(1);\n    if (k == 2) {\nblock_3:\n        h(2);\n        return 4;\n    }\n    return 0;\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 1);
        let t = s(&res[0].1);
        assert!(t.contains("{ h(2);\n        return 4; }"), "{t}");
        assert!(!t.contains("return 4; return;"), "{t}");
    }

    #[test]
    fn offers_each_goto_alone_and_skips_loops() {
        let src = "void f(s32 k) {\n    if (k == 1) {\n        goto L;\n    } else if (k == 2) {\n        goto L;\n    } else {\nL:\n        h(2);\n    }\n}\n";
        let res = variants(&cs(src), &cs("f"));
        assert_eq!(res.len(), 3);
        let looped = "void f(s32 k) {\n    while (k) {\n        if (k == 1) {\n            goto L;\n        }\n        if (k == 2) {\nL:\n            h(2);\n        }\n    }\n}\n";
        assert!(variants(&cs(looped), &cs("f")).is_empty());
    }
}
