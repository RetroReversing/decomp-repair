//! Rust-only repair: every narrow parameter written as a word parameter with a narrow local copied from it at the top,
//! the copies in the order the body first reads the parameters, assigned parameters included.
//!
//! GCC 2.7.2 emits a narrow local's copy from its word parameter where the statement stands, so the prologue's
//! `move $tN,$aK` order is the order of the copies, while narrow parameters themselves are copied in declaration order.
//! An N64 scissor builder (SN GCC 2.7.2 `-G0 -mips3 -O1`, four `s16` clamped in place, tested `x,w` then `y,h`) had
//! every instruction right but the moves of `$a2` and `$a1` swapped (10); `s32` parameters copied into `s16 x, w, y, h`
//! in that first-use order was exact. `narrow_parameters_wide_copy_all` keeps declaration order and skips assigned
//! parameters (it also moves cast reads onto the word parameter, which an assignment would make stale); this family
//! moves no reads, so an assigned parameter is safe: the local is the variable, the word parameter is read once.
//! Families:
//! * `narrow_parameters_use_order_copy`: one child, emitted only when first-use order differs from declaration order.
//!
//! Same program: each local holds the narrow value the parameter's own conversion produced, and every read and write
//! that named the parameter names the local.
use super::integer_repair_support::{edit, view};
use super::narrow_parameter_wide_copy::{parameters, width};
use super::pattern_repairs::{re, slice, span, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "narrow_parameters_use_order_copy",
    families: &["narrow_parameters_use_order_copy"],
    needs: &["source", "name"],
    order: 1002,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "narrow_parameters_use_order_copy";

type Text = Vec<char>;

/// `variants(source, name)`: nothing unless two or more narrow parameters are read in another order than declared.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let body_start = part.opening + 1;
    let region = slice(&part.clean, body_start, part.end).to_vec();
    // (first read, declaration edit, copy text)
    let mut found: Vec<(usize, Edit, Text)> = vec![];
    for (start, end, param, kind) in parameters(&part) {
        if width(&kind).is_none() {
            continue;
        }
        let p: String = param.iter().collect();
        if re(&format!(r"\b{p}_in\b")).search(&part.clean, 0).is_some()
            || re(&format!(r"(?:^|[(,=!?:;{{]|\breturn)\s*&\s*{p}\b(?!\s*(?:->|\[))")).search(&region, 0).is_some()
        {
            continue;
        }
        let Some(first) = re(&format!(r"(?<![\w.>]){p}\b")).search(&region, 0) else { continue };
        let wide = if kind.starts_with('u') { "u32" } else { "s32" };
        found.push((span(&first, 0).0, (start, end, cs(&format!("{wide} {p}_in"))), cs(&format!("\n    {kind} {p} = {p}_in;"))));
    }
    if found.len() < 2 {
        return vec![];
    }
    let mut ordered: Vec<usize> = (0..found.len()).collect();
    ordered.sort_by_key(|&i| found[i].0);
    if ordered.iter().enumerate().all(|(k, &i)| k == i) {
        return vec![];
    }
    let mut edits: Vec<Edit> = found.iter().map(|f| f.1.clone()).collect();
    let copies: Text = ordered.iter().flat_map(|&i| found[i].2.iter().copied()).collect();
    edits.push((body_start, body_start, copies));
    let child = edit(source, &edits);
    if child == source {
        return vec![];
    }
    vec![(FAMILY.to_string(), child)]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_parameters_use_order_copy.variants" => {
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

    // the scissor builder's shape: clamped (assigned) parameters, first read x, w, y, h
    #[test]
    fn copies_follow_first_use_with_assigned_parameters() {
        let src = "s32 f(s16 x, s16 y, s16 w, s16 h) {\n    if ((x <= 0 && w <= 0) || (y <= 0 && h <= 0)) {\n        return 1;\n    }\n    if (x <= 0) x = 0;\n    g(x, y, w, h);\n    return 0;\n}\n";
        let out = run(src);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0], "s32 f(s32 x_in, s32 y_in, s32 w_in, s32 h_in) {\n    s16 x = x_in;\n    s16 w = w_in;\n    s16 y = y_in;\n    s16 h = h_in;\n    if ((x <= 0 && w <= 0) || (y <= 0 && h <= 0)) {\n        return 1;\n    }\n    if (x <= 0) x = 0;\n    g(x, y, w, h);\n    return 0;\n}\n");
    }

    #[test]
    fn declaration_order_use_is_left_to_the_other_family() {
        assert!(run("void f(s16 a, s16 b) {\n    g(a, b);\n}\n").is_empty());
    }

    #[test]
    fn address_taken_parameter_stays() {
        assert!(run("void f(s16 a, s16 b, u8 c) {\n    g(&b, a);\n}\n").is_empty());
    }
}
