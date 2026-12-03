//! Rust-only repair: m2c's shared exit tail (`block_N:` reached by `goto` from several arms) written as one copy per
//! site, with the branch order inside each copy turned round.
//!
//! ```text
//! if (a) goto block_9;                 if (a) {
//! ...                                      if (g() != 0) { B; return; }
//! if (b) {                                 A; return;
//! block_9:                       ->    }
//!     if (g() == 0) { A; return; }     ...
//!     B; return;                       if (b) {
//! }                                        if (g() != 0) { B; return; }
//!                                          A; return;
//!                                      }
//! ```
//!
//! m2c prints the tail's leading test the way the compiler laid it out after cross-jumping: `if (g() == 0) { A }` with
//! the fall-through code `B` below it. Written as a per-site copy (`goto_exit_tail_copy`) the copy alone is no better:
//! each copy keeps the shared version's block order, so the first scheduler sees the same two arms and the branches
//! still point the way cross-jumping left them. With the test inverted in every copy (`g() != 0` takes `B`, `A` falls
//! through) the arms swap places in the insn stream, the copies' delay slots and the jump to the shared epilogue
//! change, and the cross-jump finds the tails again. The two edits only pay off together: in a 5,800-instruction
//! N64 menu handler (SN GCC 2.8.1 `-O2`) three sites of a save-dialog tail went 1365 -> 1270 as flipped copies; the
//! same copies in the original order, and the flip of the shared tail alone, stayed at 1365.
//!
//! The labelled run is the one `goto_exit_tail_copy` copies (no inner labels or jumps, ends the function). It must
//! begin with `if (COND) { A }` with no `else`, `A` ending in a `return`, and be followed by `B`, which ends in a
//! `return` too. The tail's own place is rewritten as the flipped copy, the label is dropped, and every `goto`
//! becomes a braced flipped copy. One child flips everything; each `goto` is also offered alone (with the original
//! tail left in place), because other copies may not want the flip.
use super::goto_exit_tail_copy::{tails, Tail};
use super::integer_repair_support::{edit, view};
use super::label_if_goto_copy::{close_of, skip_ws};
use super::pattern_repairs::{finditer, negate, re};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "goto_exit_tail_flip_copy",
    families: &["goto_exit_tail_flip_copy"],
    needs: &["source", "name"],
    order: 61,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "goto_exit_tail_flip_copy";
const MAX_SINGLE: usize = 24;

type Text = Vec<char>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn ends_in_return(text: &str) -> bool {
    re(r"\breturn\b[^;{}]*;\s*\Z").search(&cs(text), 0).is_some()
}

/// `if (C) { A } B` as `if (!C) { B } A` (`None`: the text has another shape, or an arm that does not return).
fn flipped(body: &str) -> Option<String> {
    let b = cs(body.trim());
    if !(b.starts_with(&cs("if")) && !b.get(2).is_some_and(|c| c.is_alphanumeric() || *c == '_')) {
        return None;
    }
    let open = skip_ws(&b, 2);
    if b.get(open) != Some(&'(') {
        return None;
    }
    let close = close_of(&b, open)?;
    let cond = s(&b[open + 1..close]);
    let brace = skip_ws(&b, close + 1);
    if b.get(brace) != Some(&'{') {
        return None;
    }
    let end = close_of(&b, brace)?;
    let arm = s(&b[brace + 1..end]).trim().to_string();
    let rest = s(&b[end + 1..]).trim().to_string();
    if rest.is_empty() || rest.starts_with("else") || !ends_in_return(&arm) || !ends_in_return(&rest) {
        return None;
    }
    let inverse = match negate(&cs(cond.trim())) {
        Some(n) => s(&n),
        None => format!("!({})", cond.trim()),
    };
    Some(format!("if ({inverse}) {{ {rest} }}\n{arm}"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let sig_from = part.opening.saturating_sub(400);
    let is_void = re(&format!(r"\bvoid\s+{}\s*\(", s(name))).search(&clean[sig_from..part.opening], 0).is_some();
    let mut out: Vec<(Text, Text)> = vec![];
    for t in tails(source, clean, part.opening, part.end, is_void) {
        let Tail { label, span, run, body } = &t;
        let Some(flip) = flipped(body) else { continue };
        // a label stacked on this one would be left pointing into the flipped copy
        if !clean[span.1..run.0].iter().all(|c| c.is_whitespace()) {
            continue;
        }
        let goto_re = re(&format!(r"\bgoto\s+{label}\s*;"));
        let gotos: Vec<(usize, usize)> = finditer(&goto_re, clean, part.opening, part.end)
            .iter()
            .map(|g| (g[0].unwrap(), g[1].unwrap()))
            .collect();
        if gotos.is_empty() {
            continue;
        }
        let copy = cs(&format!("{{ {flip} }}"));
        let mut all: Vec<(usize, usize, Text)> = gotos.iter().map(|&(a, b)| (a, b, copy.clone())).collect();
        all.push((span.0, span.1, vec![]));
        all.push((run.0, run.1, cs(&format!("{flip}\n"))));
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
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_exit_tail_flip_copy.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SRC: &str = "void f(s32 k) {\n    if (k == 1) {\n        h(1);\n        goto block_9;\n    }\n    if (k == 2) {\n        h(3);\n        goto block_9;\n    }\n    if (k == 3) {\nblock_9:\n        if (g() == 0) {\n            D_1 = 1;\n            return;\n        }\n        D_1 = 0;\n        h(2);\n        return;\n    }\n}\n";

    #[test]
    fn flips_the_test_in_every_copy() {
        let res = variants(&cs(SRC), &cs("f"));
        assert_eq!(res.len(), 3, "all together, then each goto alone");
        let t = s(&res[0].1);
        assert!(!t.contains("goto"), "{t}");
        assert!(!t.contains("block_9:"), "{t}");
        assert_eq!(t.matches("if (g() != 0) {").count(), 3, "{t}");
        assert_eq!(t.matches("g() == 0").count(), 0, "{t}");
        let i = t.find("if (g() != 0) { D_1 = 0;").expect(&t);
        assert!(t[i..].contains("D_1 = 0;\n        h(2);\n        return; }\nD_1 = 1;\n            return;"), "{t}");
        let one = s(&res[1].1);
        assert!(one.contains("block_9:") && one.matches("goto").count() == 1, "{one}");
    }

    #[test]
    fn wraps_a_compound_test_and_leaves_other_shapes() {
        let src = SRC.replace("g() == 0", "g() == 0 && h(0)");
        let t = s(&variants(&cs(&src), &cs("f"))[0].1);
        assert!(t.contains("if (!(g() == 0 && h(0))) {"), "{t}");
        let plain = SRC.replace("if (g() == 0) {\n            D_1 = 1;\n            return;\n        }\n", "");
        assert!(variants(&cs(&plain), &cs("f")).is_empty());
    }

    #[test]
    fn needs_a_returning_arm_and_no_else() {
        let src = SRC.replace("D_1 = 1;\n            return;", "D_1 = 1;");
        assert!(variants(&cs(&src), &cs("f")).is_empty());
        let with_else = SRC.replace("        }\n        D_1 = 0;\n        h(2);\n        return;\n", "        } else {\n            h(2);\n        }\n        return;\n");
        assert!(variants(&cs(&with_else), &cs("f")).is_empty());
    }
}
