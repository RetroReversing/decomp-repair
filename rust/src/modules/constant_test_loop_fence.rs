//! Rust-only repair: an empty `do { } while (0);` in front of an `if` that tests a variable against a constant an
//! earlier test of the same block already used, when the statement before it is an `if` whose body always leaves.
//!
//! ```text
//! if (a == 1) { ...; return; }            if (a == 1) { ...; return; }
//! if (b != 0) { ...; return; }     ->     if (b != 0) { ...; return; }
//! if (c == 1) { ... }                     do { } while (0);
//!                                         if (c == 1) { ... }
//! ```
//!
//! The program is the same. What changes is how far GCC's first CSE pass carries the register that holds the
//! constant: CSE follows a jump to a label used once and keeps walking, so the `1` loaded for `a == 1` is reused by
//! every later `== 1`, `= 1` and `!= 1` on that path, and its register then lives far past the first test. The empty
//! loop leaves a loop-end note that the first pass never crosses (`cse_end_of_basic_block` stops there before loop
//! optimization) while the second pass, after loop optimization, ignores it. In the game the later tests got either a
//! fresh `li` (in the first pass's path no longer) or the shared register (reached by the second pass only), and
//! because the shared register no longer lives past the first test while it is CSE'd, the loaded value stays the
//! canonical copy there (`bne $a1, $v1` against the global's value, not against the constant register), and the
//! global allocator no longer gives the constant's long-lived register the callee-saved register a parameter copy
//! needed. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1 `-O2`) one fence in front of the third of four
//! early-return tests took the judge from 2825 to 1590 (and to 1365 with the next fence and a hoisted initializer).
//!
//! The fence is scaffolding a developer would not write; the children are proposals to measure. Sites: an `if` unit
//! (not the first of its block, not after a label) whose previous unit is an `if` whose body leaves (`return`,
//! `goto`, `break` or `continue`), when either that previous test compares (`==`/`!=`) against an integer literal or
//! this one compares against a literal an earlier unit of the block also compares against. A second fence right after
//! the first early-return test of the same chain took the handler on to 1825 before its initializer moved. One child
//! per site, nearest the start of the function first.
use super::arm_flow_kit::{exits, is_label, keyword_at, matching, skip_ws, units, line_indent};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_test_loop_fence",
    families: &["constant_test_loop_fence"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "constant_test_loop_fence";
const LIMIT: usize = 24;
const FENCE: &str = "do { } while (0);";

fn is_id(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// The integer literals compared with `==` or `!=` in `clean[lo..hi]`, as their text.
fn compared_literals(clean: &[char], lo: usize, hi: usize) -> Vec<String> {
    let mut out = vec![];
    let mut i = lo;
    while i + 1 < hi {
        if (clean[i] == '=' || clean[i] == '!') && clean[i + 1] == '=' && (i == 0 || !"=!<>".contains(clean[i - 1])) {
            let j = skip_ws(clean, i + 2);
            let mut k = j;
            while k < hi && is_id(clean[k]) {
                k += 1;
            }
            let word: String = clean[j..k].iter().collect();
            if !word.is_empty() && word.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                out.push(word.trim_end_matches(['u', 'U', 'l', 'L']).to_string());
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    out
}

/// `if (cond) body` whose body (and every `else`) leaves.
fn if_exits(clean: &[char], a: usize, b: usize) -> bool {
    if !keyword_at(clean, a, "if") {
        return false;
    }
    let p = skip_ws(clean, a + 2);
    let Some(close) = matching(clean, p) else { return false };
    // a plain `if` without `else`: its body must leave
    exits(clean, close + 1, b)
}

/// The fenced site's second child: `v = K;` written just before the exiting test (unit `k - 2`), moved to the head of
/// that test's body, when the test's condition and the rest of the block never name `v` and the function's next
/// mention of `v` after the block assigns it. The constant then no longer sits in a register across the test.
fn sink_initializer(clean: &[char], source: &[char], list: &[(usize, usize)], k: usize, block_end: usize) -> Option<Vec<Edit>> {
    if k < 2 {
        return None;
    }
    let (ia, ib) = list[k - 2];
    let unit: String = clean[ia..ib].iter().collect();
    let body = unit.trim().strip_suffix(';')?;
    let (name, value) = body.split_once('=')?;
    let (name, value) = (name.trim(), value.trim());
    if name.is_empty() || !name.chars().all(is_id) || value.is_empty() || value.starts_with('=')
        || !value.chars().all(|c| c.is_ascii_alphanumeric()) || !value.chars().next().is_some_and(|c| c.is_ascii_digit())
    {
        return None;
    }
    let mentions = |lo: usize, hi: usize| -> Vec<usize> {
        let w: Vec<char> = name.chars().collect();
        let mut out = vec![];
        let mut i = lo;
        while i + w.len() <= hi {
            if clean[i..i + w.len()] == w[..] && (i == 0 || !is_id(clean[i - 1])) && (i + w.len() >= clean.len() || !is_id(clean[i + w.len()])) {
                out.push(i);
                i += w.len();
            } else {
                i += 1;
            }
        }
        out
    };
    let (pa, pb) = list[k - 1];
    let pp = skip_ws(clean, pa + 2);
    let pc = matching(clean, pp)?;
    let open = skip_ws(clean, pc + 1);
    if clean.get(open) != Some(&'{') || !mentions(pp, pc).is_empty() || mentions(open, pb).is_empty() {
        return None;
    }
    if !mentions(list[k].0, block_end).is_empty() {
        return None;
    }
    if let Some(&next) = mentions(block_end, clean.len()).first() {
        let after = skip_ws(clean, next + name.chars().count());
        if clean.get(after) != Some(&'=') || clean.get(after + 1) == Some(&'=') {
            return None;
        }
    }
    let first = skip_ws(clean, open + 1);
    let ind: String = line_indent(source, first).iter().collect();
    let text: String = source[ia..ib].iter().collect();
    Some(vec![(ia, list[k - 1].0, vec![]), (open + 1, open + 1, cs(&format!("\n{}{}", ind, text.trim())))])
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let open = part.opening;
    let Some(close) = matching(clean, open) else { return vec![] };
    let mut sites = vec![];
    for o in open..close {
        if clean[o] != '{' {
            continue;
        }
        let Some(c) = matching(clean, o) else { continue };
        let Some(list) = units(clean, o + 1, c) else { continue };
        for k in 1..list.len() {
            let (a, b) = list[k];
            if !keyword_at(clean, a, "if") {
                continue;
            }
            let p = skip_ws(clean, a + 2);
            let Some(pc) = matching(clean, p) else { continue };
            let mine = compared_literals(clean, p, pc);
            let (pa, pb) = list[k - 1];
            if is_label(clean, pa, pb) || !if_exits(clean, pa, pb) {
                continue;
            }
            // an earlier unit of this block compares against the same literal, or the exiting test just before
            // compares against one (its constant register is what the fence keeps from flowing on)
            let earlier = compared_literals(clean, list[0].0, pb);
            let pp = skip_ws(clean, pa + 2);
            let previous = matching(clean, pp).map(|e| compared_literals(clean, pp, e)).unwrap_or_default();
            if !mine.iter().any(|m| earlier.contains(m)) && previous.is_empty() {
                continue;
            }
            // not already fenced
            let before: String = clean[list[k - 1].0..a].iter().collect();
            if before.contains("while (0)") {
                continue;
            }
            let _ = b;
            sites.push((a, sink_initializer(clean, source, &list, k, c)));
        }
    }
    sites.sort_by_key(|s| s.0);
    sites.dedup_by_key(|s| s.0);
    let mut out = vec![];
    for (a, sink) in sites {
        let ind: String = line_indent(source, a).iter().collect();
        let fence: Edit = (a, a, cs(&format!("{}\n{}", FENCE, ind)));
        let mut children = vec![vec![fence.clone()]];
        if let Some(extra) = sink {
            let mut both = vec![fence];
            both.extend(extra);
            children.push(both);
        }
        for edits in children {
            let child = edit(source, &edits);
            if child != source {
                out.push((cs(FAMILY), child));
                if out.len() >= LIMIT {
                    return out;
                }
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_test_loop_fence.variants" => {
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
    fn the_fence_goes_before_the_later_test() {
        let out = texts("void f(void) {\n    if (k) {\n        if (a == 1) {\n            g(1);\n            return;\n        }\n        if (b != 0) {\n            g(2);\n            return;\n        }\n        if (c == 1) {\n            g(3);\n            return;\n        }\n        h();\n    }\n}\n");
        // after the first test (it compares against a literal) and before the third (same literal as the first)
        assert_eq!(out.len(), 2);
        assert!(out[0].contains("        }\n        do { } while (0);\n        if (b != 0) {"));
        assert_eq!(
            out[1],
            "void f(void) {\n    if (k) {\n        if (a == 1) {\n            g(1);\n            return;\n        }\n        if (b != 0) {\n            g(2);\n            return;\n        }\n        do { } while (0);\n        if (c == 1) {\n            g(3);\n            return;\n        }\n        h();\n    }\n}\n"
        );
    }

    #[test]
    fn the_initializer_moves_into_the_fenced_test() {
        let out = texts("void f(void) {\n    s32 v;\n    if (k) {\n        v = 0; if (a == 1) {\n            if (b) {\n                v = 2;\n            }\n            g(v);\n            return;\n        }\n        if (c != 0) {\n            return;\n        }\n    }\n    v = 3;\n    g(v);\n}\n");
        assert!(out.contains(&"void f(void) {\n    s32 v;\n    if (k) {\n        if (a == 1) {\n            v = 0;\n            if (b) {\n                v = 2;\n            }\n            g(v);\n            return;\n        }\n        do { } while (0);\n        if (c != 0) {\n            return;\n        }\n    }\n    v = 3;\n    g(v);\n}\n".to_string()));
        // read after the block without a fresh assignment: no sink
        let out = texts("void f(void) {\n    s32 v;\n    if (k) {\n        v = 0; if (a == 1) {\n            g(v);\n            return;\n        }\n        if (c != 0) {\n            return;\n        }\n    }\n    g(v);\n}\n");
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn other_shapes_stay() {
        // the previous if does not leave
        assert!(texts("void f(void) {\n    if (a == 1) {\n        g(1);\n    }\n    if (c == 1) {\n        g(3);\n    }\n}\n").is_empty());
        // no compare against a literal before
        assert!(texts("void f(void) {\n    if (a) {\n        return;\n    }\n    if (c == 1) {\n        g(3);\n    }\n}\n").is_empty());
        // already fenced
        assert!(texts("void f(void) {\n    if (a == 1) {\n        return;\n    }\n    do { } while (0);\n    if (c == 1) {\n        g(3);\n    }\n}\n").is_empty());
    }
}
