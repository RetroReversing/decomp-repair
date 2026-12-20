//! Rust-only repair: a function whose body was written several statements to a line, laid out again with every
//! statement on a line of its own.
//!
//! ```text
//! void *f(u8 *arg0) {                        void *f(u8 *arg0) {
//!     T a; T b; arg0 = g(arg0); D = D + 1;       T a;
//!     D = D & 0xFFF; ...                ->       T b;
//! }                                              arg0 = g(arg0);
//!                                                D = D + 1;
//!                                                D = D & 0xFFF;
//!                                                ...
//! ```
//!
//! Measured (IDO 5.3 `-O1 -mips1 -G 0`, a 214-instruction display-list and matrix builder in an N64 puzzle game,
//! 119 -> 59 alone, then 0 with `frame_scalar_aggregate_member`, `declaration_scope_hoist`, `ido_sp_declaration_order`
//! and `store_run_order`): a search had left the whole body on one line. IDO's as1 schedules by source line numbers
//! (`same_line_run_offset_layout` has the evidence: deleting only the `.loc` lines of ugen's output changed the
//! order), so statements on one line are reordered by the scheduler's own priorities while statements on separate
//! lines keep their order; the target's `lui $at` before an `andi` of the next statement was the separate-line order.
//! Several families already lay out a packed source before they look for their own shape (`reload_temp_inline`), but
//! none offered the laid-out function itself, so a greedy chain could not leave the one-line body.
//!
//! Child: `line_scan::layout` of the function (each statement and each brace on a line of its own), offered only when
//! a line of the body holds two statements or a brace beside a statement (`line_scan::packed`). The program is the
//! same; only where its lines break changes.
use super::line_scan::{layout, packed};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "packed_body_layout",
    families: &["packed_body_layout"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "packed_body_layout";

/// `variants(source, name)`: the laid-out function as one child, when the body is packed.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if name.is_empty() || !packed(source, name) {
        return Vec::new();
    }
    match layout(source, name) {
        Some(laid) if !laid.is_empty() && laid != source => vec![(cs(FAMILY), laid)],
        _ => Vec::new(),
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "packed_body_layout.variants" => {
            if a.len() < 2 {
                return None;
            }
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str, name: &str) -> Vec<String> {
        variants(&cs(src), &cs(name)).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn one_line_body_is_laid_out_one_statement_per_line() {
        // the shape of the display-list builder's saved best (IDO 5.3 -O1): declarations, a call, a global's two
        // updates and a block, all on one line
        let src = "void *f(u8 *arg0) {\n    s32 sp44; void *sp3C; arg0 = g(arg0, D_1); D_2 = D_2 + 1; D_2 = D_2 & 0xFFF; { void *sp40; sp40 = arg0; arg0 += 8; *(s32 *)sp40 = 0; } return arg0;\n}\n";
        let out = kids(src, "f");
        assert_eq!(out.len(), 1, "{out:#?}");
        let laid = &out[0];
        for line in ["D_2 = D_2 + 1;", "D_2 = D_2 & 0xFFF;", "arg0 = g(arg0, D_1);", "return arg0;"] {
            assert!(laid.lines().any(|l| l.trim() == line), "{line} not on its own line:\n{laid}");
        }
        // nothing was added or lost: the same characters apart from whitespace
        let squash = |s: &str| s.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        assert_eq!(squash(laid), squash(src));
    }

    #[test]
    fn a_laid_out_function_has_no_child() {
        let src = "void f(void) {\n    D_2 = D_2 + 1;\n    D_2 = D_2 & 0xFFF;\n}\n";
        assert!(kids(src, "f").is_empty());
    }

    #[test]
    fn another_function_name_has_no_child() {
        let src = "void f(void) {\n    D_2 = D_2 + 1; D_2 = D_2 & 0xFFF;\n}\n";
        assert!(kids(src, "g").is_empty());
    }

    #[test]
    fn dispatch_decodes_its_arguments() {
        // `u:` text with `\N` for a newline, `\P`/`\Q` for parentheses and `\B`/`\D` for braces (fmt.rs)
        let src = "u:void f\\Pvoid\\Q \\B\\N    a = 1; b = 2;\\N\\D\\N";
        let answer = dispatch("packed_body_layout.variants", &[src, "u:f"]).unwrap();
        assert!(answer.starts_with("[(") && answer != "[]", "{answer}");
        assert!(dispatch("packed_body_layout.variants", &["u:x"]).is_none());
    }
}
