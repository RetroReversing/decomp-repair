//! Rust-only repair: an `if`/`else` that picks one of two values, with its `else` arm moved out of line behind the
//! rest of the block and reached by a `goto`, jumping back after it.
//!
//! ```text
//! if (c) {                        if (!(c)) goto else_out_1;
//!     p = a;                      p = a;
//! } else {                   ->   else_back_1:
//!     p = b;                      rest;
//! }                               if (0) {
//! rest;                           else_out_1:
//!                                     p = b;
//!                                     goto else_back_1;
//!                                 }
//! ```
//!
//! The game's code has the `else` arm's block placed after the end of the code that follows (`beqz; lui` into an
//! out-of-line `j back; addiu` pair), which GCC 2.8 only writes when the arm sits there in the source: its jump pass
//! never moves a block. In a 5,800-instruction N64 menu handler (SN GCC 2.8.1) choosing between two name tables this
//! way took the judge from 3410 to 3200. The `if (0)` around the moved arm is scaffolding (nothing reaches it by
//! falling through); the program does the same as before.
//!
//! The `if` has braced arms of one statement each, both assignments to the same plain identifier, and at least one
//! statement follows it in its block; that block has no labels already named like the new ones. Each such `if` gives
//! one child.
use super::arm_flow_kit::{has_label, keyword_at, matching, skip_ws, units, word_at};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "else_arm_out_of_line",
    families: &["else_arm_out_of_line"],
    needs: &["source", "name"],
    order: 98,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "else_arm_out_of_line";
const LIMIT: usize = 16;

/// The single statement of the braced block opening at `open` and its target identifier, when it is `name = ...;`.
fn single_assignment(clean: &[char], open: usize) -> Option<(usize, usize, String)> {
    let close = matching(clean, open)?;
    let list = units(clean, open + 1, close)?;
    if list.len() != 1 {
        return None;
    }
    let (a, b) = list[0];
    let w = word_at(clean, a);
    if w.is_empty() || matches!(w.as_str(), "if" | "return" | "goto" | "while" | "for" | "do" | "switch") {
        return None;
    }
    let after = skip_ws(clean, a + w.chars().count());
    if clean.get(after) != Some(&'=') || clean.get(after + 1) == Some(&'=') || clean[b - 1] != ';' {
        return None;
    }
    Some((a, b, w))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let Some(body_end) = matching(clean, part.opening) else { return vec![] };
    let text: String = source.iter().collect();
    let mut out = vec![];
    let mut n = 1;
    for k in part.opening..body_end {
        if clean[k] != '{' {
            continue;
        }
        let Some(close) = matching(clean, k) else { continue };
        let Some(list) = units(clean, k + 1, close) else { continue };
        for (i, &(a, b)) in list.iter().enumerate() {
            if i + 1 >= list.len() || !keyword_at(clean, a, "if") {
                continue;
            }
            let p = skip_ws(clean, a + 2);
            if clean.get(p) != Some(&'(') {
                continue;
            }
            let Some(pc) = matching(clean, p) else { continue };
            let t_open = skip_ws(clean, pc + 1);
            if clean.get(t_open) != Some(&'{') {
                continue;
            }
            let Some(t_close) = matching(clean, t_open) else { continue };
            let e = skip_ws(clean, t_close + 1);
            if !keyword_at(clean, e, "else") {
                continue;
            }
            let e_open = skip_ws(clean, e + 4);
            if clean.get(e_open) != Some(&'{') {
                continue;
            }
            let Some(e_close) = matching(clean, e_open) else { continue };
            if e_close + 1 != b {
                continue;
            }
            let (Some((ta, tb, tv)), Some((ea, eb, ev))) = (single_assignment(clean, t_open), single_assignment(clean, e_open)) else { continue };
            if tv != ev || has_label(clean, k + 1, close) {
                continue;
            }
            while text.contains(&format!("else_out_{n}")) || text.contains(&format!("else_back_{n}")) {
                n += 1;
            }
            let (out_l, back_l) = (format!("else_out_{n}"), format!("else_back_{n}"));
            n += 1;
            let cond: String = source[p + 1..pc].iter().collect();
            let then_s: String = source[ta..tb].iter().collect();
            let else_s: String = source[ea..eb].iter().collect();
            let indent: String = super::arm_flow_kit::line_indent(source, a).into_iter().collect();
            let head = format!("if (!({cond})) goto {out_l};\n{indent}{then_s}\n{indent}{back_l}:\n{indent}");
            let last_end = list[list.len() - 1].1;
            let tail = format!("\n{indent}if (0) {{\n{indent}{out_l}:\n{indent}    {else_s}\n{indent}    goto {back_l};\n{indent}}}");
            let edits: Vec<Edit> = vec![(a, list[i + 1].0, cs(&head)), (last_end, last_end, cs(&tail))];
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
        "else_arm_out_of_line.variants" => {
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
    fn the_else_arm_moves_behind_the_block() {
        let source = "void f(void) {\n    if (g) {\n        if (locked != 0) {\n            p = alt;\n        } else {\n            p = main;\n        }\n        *p = 1;\n    }\n}\n";
        let out = texts(source);
        assert_eq!(out.len(), 1);
        assert_eq!(
            out[0],
            "void f(void) {\n    if (g) {\n        if (!(locked != 0)) goto else_out_1;\n        p = alt;\n        else_back_1:\n        *p = 1;\n        if (0) {\n        else_out_1:\n            p = main;\n            goto else_back_1;\n        }\n    }\n}\n"
        );
    }

    #[test]
    fn other_shapes_stay() {
        // different targets, a longer arm, or nothing after the if
        assert!(texts("void f(void) {\n    if (c) {\n        p = a;\n    } else {\n        q = b;\n    }\n    *p = 1;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (c) {\n        p = a;\n    } else {\n        p = b;\n        q = 1;\n    }\n    *p = 1;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    if (c) {\n        p = a;\n    } else {\n        p = b;\n    }\n}\n").is_empty());
    }
}
