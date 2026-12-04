//! Rust-only repair: the first statements after an `if`/`else`, written at the end of each arm that falls through.
//!
//! ```text
//! if (c) { A }                 if (c) { A      S1; S2; }
//! else   { B }            ->   else   { B      S1; S2; }
//! S1; S2; S3;                  S3;
//! ```
//!
//! GCC's cross-jumping merges the identical tails of the two arms back into one copy after allocation, so m2c's
//! statements after the join and the game's per-arm copies compile to the same instructions; but before jump2 every
//! copy is a use of its operands, and the register allocator's priorities (refs over live length) change. Only a
//! leading part of the run after the chain may belong to the arms (the rest can be a different statement the game wrote
//! after the join), so one child is offered per length of that part (1 to 4 statements). In a 5,800-instruction N64
//! menu handler (SN GCC 2.8.1) copying two statements of three into both arms of a screen-selection test took the
//! judge from 8780 to 7975; `tail_statement_into_arms` copies one statement that closes its block, and
//! `trailing_call_into_arms` a run of calls to one function.
//!
//! The chain is a braced `if`/`else` that is not itself an `else if`; an arm that always leaves (`return`, `goto`,
//! `break`, `continue`) is left alone, and a chain whose arms both leave is skipped. The copied statements are plain
//! `;` statements: no keyword statements, labels or declarations.
use super::arm_flow_kit::{exits, has_label, keyword_at, line_indent, matching, skip_ws, trim_end_at, unit_end};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "chain_prefix_run_into_arms",
    families: &["chain_prefix_run_into_arms"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "chain_prefix_run_into_arms";
const LIMIT: usize = 48;
const MAX_RUN: usize = 4;
const KEYWORDS: &[&str] = &[
    "return", "break", "continue", "goto", "if", "else", "for", "while", "do", "switch", "case", "default", "typedef",
    "struct", "union", "enum", "static", "extern", "register", "const", "volatile",
];

/// The plain `;` statements that follow `from`, up to `MAX_RUN`: `(start, end)` each, end past the `;`.
fn run_after(clean: &[char], from: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut i = skip_ws(clean, from);
    while out.len() < MAX_RUN && i < hi {
        let c = clean[i];
        if c == '{' || c == '}' || c == ';' {
            break;
        }
        let w = super::arm_flow_kit::word_at(clean, i);
        if KEYWORDS.contains(&w.as_str()) {
            break;
        }
        let Some(end) = unit_end(clean, i) else { break };
        if clean[end - 1] != ';' || end > hi || has_label(clean, i, end) {
            break;
        }
        out.push((i, end));
        i = skip_ws(clean, end);
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let hi = part.end.saturating_sub(1);
    let mut out = vec![];
    let else_before = re(r"\belse\s*$");
    for m in finditer(&re(r"(?<![\w.])if\s*\("), clean, part.opening + 1, hi) {
        let (fs, fe) = (m[0].unwrap(), m[1].unwrap());
        if else_before.search(&clean[..fs], 0).is_some() {
            continue;
        }
        let Some(cond_close) = matching(clean, fe - 1) else { continue };
        let first = skip_ws(clean, cond_close + 1);
        if clean.get(first) != Some(&'{') {
            continue;
        }
        let Some(first_close) = matching(clean, first) else { continue };
        let e = skip_ws(clean, first_close + 1);
        if !keyword_at(clean, e, "else") {
            continue;
        }
        let second = skip_ws(clean, e + 4);
        if clean.get(second) != Some(&'{') {
            continue;
        }
        let Some(second_close) = matching(clean, second) else { continue };
        let run = run_after(clean, second_close + 1, hi);
        if run.is_empty() {
            continue;
        }
        let arms = [(first, first_close), (second, second_close)];
        let falls: Vec<bool> = arms.iter().map(|&(o, c)| !exits(clean, o, c + 1)).collect();
        if !falls[0] && !falls[1] {
            continue;
        }
        let indent: Vec<char> = {
            let mut v = line_indent(source, fs);
            v.extend(cs("    "));
            v
        };
        for k in 1..=run.len() {
            let mut edits: Vec<Edit> = vec![];
            let statements: Vec<Vec<char>> = run[..k].iter().map(|&(a, b)| source[a..b].to_vec()).collect();
            for (arm, &(_, close)) in arms.iter().enumerate() {
                if !falls[arm] {
                    continue;
                }
                let at = trim_end_at(source, close);
                let mut text = vec![];
                for s in &statements {
                    text.push('\n');
                    text.extend_from_slice(&indent);
                    text.extend_from_slice(s);
                }
                edits.push((at, at, text));
            }
            edits.push((second_close + 1, run[k - 1].1, vec![]));
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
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
        "chain_prefix_run_into_arms.variants" => {
            let v = variants(&super::fmt::text(a[0]), &super::fmt::text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn copies_the_leading_statements_into_both_arms() {
        let source = "void f(void) {\n    if (a != 0) {\n        x = 1;\n    } else {\n        x = 2;\n    }\n    y = 1;\n    g(0);\n    h(2);\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 3);
        assert_eq!(
            out[1],
            "void f(void) {\n    if (a != 0) {\n        x = 1;\n        y = 1;\n        g(0);\n    } else {\n        x = 2;\n        y = 1;\n        g(0);\n    }\n    h(2);\n}\n"
        );
        assert!(out[2].ends_with("    }\n}\n"));
    }

    #[test]
    fn leaves_an_arm_that_returns_alone() {
        let source = "void f(void) {\n    if (a) {\n        return;\n    } else {\n        x = 2;\n    }\n    y = 1;\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "void f(void) {\n    if (a) {\n        return;\n    } else {\n        x = 2;\n        y = 1;\n    }\n}\n");
    }

    #[test]
    fn skips_keyword_statements_else_if_and_labels() {
        assert!(texts("void f(void) {\n    if (a) {\n        x = 1;\n    } else {\n        x = 2;\n    }\n    return;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (q) {\n        z = 0;\n    } else if (a) {\n        x = 1;\n    } else {\n        x = 2;\n    }\n    y = 1;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (a) {\n        x = 1;\n    } else {\n        x = 2;\n    }\nL:\n    y = 1;\n}\n").is_empty());
    }
}
