//! Rust-only repair: an `if` arm that ends with the same tail the function's block ends with, folded into an
//! `else if` that lets the arm fall to that one tail.
//!
//! ```text
//! if (c1) { B; T }                if (c1) { B }
//! if (c2) { C }            ->     else if (c2) { C }
//! T                               T
//! ```
//!
//! `T` is the run of statements that closes the enclosing block and always leaves (`checkPak(1); return;`). The
//! first arm repeated it only because m2c laid the join out twice; cross-jumping merges the copies after allocation,
//! but the arm written with its own copy is a block of its own for the allocator and the scheduler, and the second
//! test is reached by a jump from the first arm instead of by falling out of an `else`. In a 5,800-instruction N64
//! menu handler (SN GCC 2.8.1) writing the second test as an `else if` of the first and dropping the arm's copy of
//! the tail took the judge from 8780 to 7975 (its step 2 of four, each found by hand).
//!
//! Offered only for an `if` with no `else` whose arm ends with all of the block's closing run, followed by a second
//! braced `if` with no `else`; the arm then always leaves, so the second test was never reached after it and the
//! chain means the same. Tails holding a label stay as they are.
use super::arm_flow_kit::{block_exits, exits, has_label, keyword_at, matching, skip_ws, squeeze, unit_end, units};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "arm_tail_into_else_if",
    families: &["arm_tail_into_else_if"],
    needs: &["source", "name"],
    order: 97,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "arm_tail_into_else_if";
const LIMIT: usize = 24;

/// The end of a braced `if` that has no `else`, from the `if` at `at`: `(close_of_brace + 1)`.
fn plain_if(clean: &[char], at: usize) -> Option<usize> {
    if !keyword_at(clean, at, "if") {
        return None;
    }
    let p = skip_ws(clean, at + 2);
    let cond = matching(clean, p)?;
    let b = skip_ws(clean, cond + 1);
    if clean.get(b) != Some(&'{') {
        return None;
    }
    let close = matching(clean, b)?;
    (!keyword_at(clean, skip_ws(clean, close + 1), "else")).then_some(close + 1)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let hi = part.end.saturating_sub(1);
    let else_before = re(r"\belse\s*$");
    let mut out = vec![];
    for m in finditer(&re(r"(?<![\w.])if\s*\("), clean, part.opening + 1, hi) {
        let fs = m[0].unwrap();
        if else_before.search(&clean[..fs], 0).is_some() {
            continue;
        }
        let Some(end1) = plain_if(clean, fs) else { continue };
        let second = skip_ws(clean, end1);
        let Some(end2) = plain_if(clean, second) else { continue };
        // the rest of the enclosing block: units up to its closing brace
        let mut rest = vec![];
        let mut i = skip_ws(clean, end2);
        let mut ok = true;
        while i < hi && clean[i] != '}' {
            match unit_end(clean, i) {
                Some(e) => {
                    rest.push((i, e));
                    i = skip_ws(clean, e);
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok || rest.is_empty() || clean.get(i) != Some(&'}') {
            continue;
        }
        let last = rest[rest.len() - 1];
        if !exits(clean, last.0, last.1) || has_label(clean, rest[0].0, last.1) {
            continue;
        }
        // the first arm's body
        let open1 = (fs..end1).find(|&k| clean[k] == '{' && matching(clean, k) == Some(end1 - 1)).unwrap_or(fs);
        if clean.get(open1) != Some(&'{') {
            continue;
        }
        let Some(arm) = units(clean, open1 + 1, end1 - 1) else { continue };
        if arm.len() <= rest.len() || !block_exits(clean, open1 + 1, end1 - 1) {
            continue;
        }
        let cut = arm.len() - rest.len();
        let tail = &arm[cut..];
        let wanted: Vec<char> = rest.iter().flat_map(|&(a, b)| squeeze(&source[a..b])).collect();
        let found: Vec<char> = tail.iter().flat_map(|&(a, b)| squeeze(&source[a..b])).collect();
        if wanted != found || has_label(clean, tail[0].0, tail[tail.len() - 1].1) {
            continue;
        }
        let edits: Vec<Edit> = vec![
            (arm[cut - 1].1, tail[tail.len() - 1].1, vec![]),
            (end1, second, cs(" else ")),
        ];
        let child = edit(source, &edits);
        if child != source {
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_tail_into_else_if.variants" => {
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
    fn folds_the_arms_copy_of_the_tail_into_an_else_if() {
        let source = "void f(void) {\n    if (a != 0) {\n        g();\n        { h(1); return; }\n    }\n    if (b == 0) {\n        k();\n        return;\n    }\n    { h(1); return; }\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void) {\n    if (a != 0) {\n        g();\n    } else if (b == 0) {\n        k();\n        return;\n    }\n    { h(1); return; }\n}\n"
        );
    }

    #[test]
    fn folds_a_run_of_plain_statements() {
        let source = "void f(void) {\n    if (a) {\n        g();\n        h(1);\n        return;\n    }\n    if (b) {\n        k();\n    }\n    h(1);\n    return;\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("    } else if (b) {\n        k();\n    }\n    h(1);\n    return;\n}"));
        assert!(!out[0].contains("g();\n        h(1);"));
    }

    #[test]
    fn leaves_other_tails_and_arms_with_an_else() {
        assert!(texts("void f(void) {\n    if (a) {\n        g();\n        return;\n    }\n    if (b) {\n        k();\n    }\n    h(1);\n    return;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (a) {\n        g();\n        return;\n    } else {\n        m();\n    }\n    if (b) {\n        k();\n    }\n    return;\n}\n").is_empty());
    }
}
