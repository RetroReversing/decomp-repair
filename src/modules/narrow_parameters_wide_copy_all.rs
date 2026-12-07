//! Rust-only repair: every narrow parameter written as a word parameter with a narrow local copied from it at the top,
//! all of them at once (`narrow_parameter_wide_copy` offers one parameter per child).
//!
//! GCC 2.7.2 expands a narrow parameter's copy with the parameter moves, before the body, but a body statement's copy
//! comes after every one of those moves. A 98-instruction N64 HUD setter (SN GCC 2.7.2 `-O1`, `s8, u8, u8, s16`) has its
//! bounds guard `(u8) arg0 < 8` read `$a0` while the `s8` copy lives in `$s1`: only a guard on the incoming word reads
//! the argument register (the copy is a separate pseudo). Widening `arg0` alone puts its copy after the other
//! parameters' moves, and the delay-slot filler then takes it instead of the last parameter's (`$a3`) move: the
//! prologue order is the target's only when every narrow parameter is widened, so copies stay in parameter order.
//! 1505 -> 0 with the record symbols in place (all four at once); each parameter alone is no better. Families:
//! * `narrow_parameters_wide_copy_all`: every parameter `narrow_parameter_wide_copy` can widen, widened together, with
//!   the reads cast to their own width or narrower on the word parameter; then the same without those reads.
//!
//! Same program: a narrow parameter's value is the low part of the word the caller passed; the copy truncates it the way
//! the parameter's own conversion did, and only reads that cast to the parameter's width or narrower read the word.
use super::integer_repair_support::edit;
use super::narrow_parameter_wide_copy::parameter_edits;
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_parameters_wide_copy_all",
    families: &["narrow_parameters_wide_copy_all"],
    needs: &["source", "name"],
    order: 1001,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_parameters_wide_copy_all";

type Text = Vec<char>;

/// `variants(source, name)`: nothing unless two or more parameters can be widened (one is the single family's child).
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let params = parameter_edits(source, name);
    if params.len() < 2 {
        return vec![];
    }
    let body_start = params[0].body_start;
    let copies: Text = params.iter().flat_map(|p| p.copy.iter().copied()).collect();
    let mut head: Vec<Edit> = params.iter().map(|p| p.declaration.clone()).collect();
    head.push((body_start, body_start, copies));
    let mut out: Vec<Text> = vec![];
    if params.iter().any(|p| !p.casts.is_empty()) {
        let mut all = head.clone();
        all.extend(params.iter().flat_map(|p| p.casts.iter().cloned()));
        out.push(edit(source, &all));
    }
    out.push(edit(source, &head));
    let mut seen: Vec<Text> = vec![];
    for child in out {
        if child != source && !seen.contains(&child) {
            seen.push(child);
        }
    }
    seen.into_iter().map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameters_wide_copy_all.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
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

    // the HUD setter's shape: a guard cast to the parameter's own width, the other reads plain
    #[test]
    fn every_narrow_parameter_widened_in_order() {
        let src = "void f(s8 a, u8 b, u8 c, s16 d) {\n    if ((u8) a < 8) {\n        if (c != 0) {\n            g(a, d, b);\n        }\n        h(c, d, a, b);\n    }\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0], "void f(s32 a_in, u32 b_in, u32 c_in, s32 d_in) {\n    s8 a = a_in;\n    u8 b = b_in;\n    u8 c = c_in;\n    s16 d = d_in;\n    if ((u8) a_in < 8) {\n        if (c != 0) {\n            g(a, d, b);\n        }\n        h(c, d, a, b);\n    }\n}\n");
        assert!(out[1].contains("if ((u8) a < 8)") && out[1].contains("    s16 d = d_in;\n"));
    }

    #[test]
    fn one_narrow_parameter_is_the_single_family() {
        assert!(run("void f(s8 a, s32 b) {\n    g(a);\n    g(a + b);\n}\n").is_empty());
    }

    #[test]
    fn assigned_or_address_taken_parameters_stay() {
        assert!(run("void f(s8 a, u8 b) {\n    a = 1;\n    g(a, &b);\n    g(a, b);\n}\n").is_empty());
    }
}
