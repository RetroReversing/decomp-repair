//! Rust-only repair: integer locals m2c named for one saved MIPS register, written as one local again.
//!
//! m2c names a local for the register it lived in (`temp_s0`, `var_s0`, `var_s0_2`) and splits one source variable
//! into a new local each time the register is assigned again. The compiler allocates those as separate pseudos, and
//! in a large function they no longer win the register the game kept them in: a 5,800-instruction N64 menu handler
//! (SN GCC 2.8.1) held a global's value, then several call results, in `$s0`, and m2c's three locals for it let a flag
//! take `$s0` and pushed another flag onto the stack (19648 -> 19165 once merged). Locals named for one saved
//! register never live at the same time in the target, so one local is a faithful spelling of them.
//!
//! Children: every same-register, same-type group merged into its first declaration, then (for groups of up to five)
//! every other subset of the group merged into the first one (m2c may have split two source variables that shared the
//! register), largest first; a larger group offers each other local merged alone.
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View};
use super::pattern_repairs::Edit;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "saved_int_local_reuse",
    families: &["saved_int_local_reuse"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "saved_int_local_reuse";
/// Groups with at most this many locals besides the first are offered every subset; larger ones each local alone.
const SUBSETS: usize = 4;

/// The saved register a m2c name stands for: `temp_s3`, `var_s3`, `var_s3_2` -> `3`; `var_fp` -> `f`.
fn saved_register(name: &[char]) -> Option<char> {
    let text: String = name.iter().collect();
    let rest = text.strip_prefix("temp_").or_else(|| text.strip_prefix("var_"))?;
    let (reg, suffix) = match rest.find('_') {
        Some(at) => (&rest[..at], &rest[at + 1..]),
        None => (rest, ""),
    };
    if !suffix.is_empty() && !suffix.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    match reg {
        "fp" => Some('f'),
        _ => {
            let mut chars = reg.chars();
            match (chars.next(), chars.next(), chars.next()) {
                (Some('s'), Some(d @ '0'..='7'), None) => Some(d),
                _ => None,
            }
        }
    }
}

/// The span of a declaration's whole line when it stands alone on it, else of the declaration itself.
fn declaration_line(part: &View, decl: &Decl) -> (usize, usize) {
    let clean = &part.clean;
    let mut start = decl.start;
    while start > 0 && (clean[start - 1] == ' ' || clean[start - 1] == '\t') {
        start -= 1;
    }
    let mut end = decl.end;
    while end < clean.len() && (clean[end] == ' ' || clean[end] == '\t') {
        end += 1;
    }
    if (start == 0 || clean[start - 1] == '\n') && end < clean.len() && clean[end] == '\n' {
        (start, end + 1)
    } else {
        (decl.start, decl.end)
    }
}

fn merged(part: &View, keep: &Decl, others: &[&Decl]) -> Vec<char> {
    let name = keep.name(part).to_vec();
    let mut edits: Vec<Edit> = vec![];
    for other in others {
        let (start, end) = declaration_line(part, other);
        edits.push((start, end, vec![]));
        for (start, end) in refs(part, other) {
            edits.push((start, end, name.clone()));
        }
    }
    edit(&part.source, &edits)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let decls = locals_for(&part);
    // Groups in declaration order: (register, type) -> declarations.
    let mut groups: Vec<((char, Vec<char>), Vec<&Decl>)> = vec![];
    for decl in &decls {
        let Some(reg) = saved_register(decl.name(&part)) else { continue };
        let key = (reg, decl.type_(&part).to_vec());
        match groups.iter_mut().find(|(k, _)| *k == key) {
            Some((_, members)) => members.push(decl),
            None => groups.push((key, vec![decl])),
        }
    }
    let mut out = vec![];
    let mut seen = std::collections::HashSet::new();
    let mut offer = |candidate: Vec<char>, out: &mut Vec<(Vec<char>, Vec<char>)>| {
        if candidate != source && seen.insert(candidate.clone()) {
            out.push((cs(FAMILY), candidate));
        }
    };
    for (_, members) in &groups {
        if members.len() < 2 {
            continue;
        }
        let keep = members[0];
        let rest = &members[1..];
        offer(merged(&part, keep, rest), &mut out);
        if rest.len() <= SUBSETS {
            // Every other subset of the rest, largest first.
            let mut masks: Vec<u32> = (1..(1u32 << rest.len()) - 1).collect();
            masks.sort_by_key(|m| std::cmp::Reverse(m.count_ones()));
            for mask in masks {
                let chosen: Vec<&Decl> = rest.iter().enumerate().filter(|(i, _)| mask & (1 << i) != 0).map(|(_, d)| *d).collect();
                offer(merged(&part, keep, &chosen), &mut out);
            }
        } else {
            for other in rest {
                offer(merged(&part, keep, &[*other]), &mut out);
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "saved_int_local_reuse.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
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
    fn merges_locals_named_for_one_saved_register() {
        let source = "void f(void) {\n    s32 temp_s0;\n    s32 var_s0;\n    s32 var_s0_2;\n    s32 var_s1;\n    temp_s0 = D_1;\n    if (temp_s0 == 1) {\n        var_s0 = g(1);\n        if (var_s0 == 0) { D_2 = var_s0; }\n    } else {\n        var_s0_2 = g(2);\n        D_3 = var_s0_2;\n    }\n    var_s1 = 0;\n}\n";
        let out = texts(source);
        let all = "void f(void) {\n    s32 temp_s0;\n    s32 var_s1;\n    temp_s0 = D_1;\n    if (temp_s0 == 1) {\n        temp_s0 = g(1);\n        if (temp_s0 == 0) { D_2 = temp_s0; }\n    } else {\n        temp_s0 = g(2);\n        D_3 = temp_s0;\n    }\n    var_s1 = 0;\n}\n";
        assert_eq!(out[0], all);
        assert_eq!(out.len(), 3);
        assert!(out[1].contains("var_s0_2 = g(2);") && out[1].contains("temp_s0 = g(1)"));
        assert!(out[2].contains("var_s0 = g(1);") && out[2].contains("temp_s0 = g(2)"));
    }

    #[test]
    fn leaves_other_types_and_registers_and_addresses() {
        assert!(texts("void f(void) {\n    s32 var_s0;\n    u8 var_s0_2;\n    var_s0 = 1;\n    var_s0_2 = 2;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 var_s0;\n    s32 var_s1;\n    var_s0 = 1;\n    var_s1 = 2;\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 var_s0;\n    s32 var_s0_2;\n    var_s0 = 1;\n    g(&var_s0_2);\n}\n").is_empty());
        assert!(texts("void f(void) {\n    s32 var_a0;\n    s32 var_a0_2;\n    var_a0 = 1;\n    var_a0_2 = 2;\n}\n").is_empty());
    }

    #[test]
    fn names_saved_registers() {
        assert_eq!(saved_register(&cs("var_s7_12")), Some('7'));
        assert_eq!(saved_register(&cs("temp_s0")), Some('0'));
        assert_eq!(saved_register(&cs("var_fp")), Some('f'));
        assert_eq!(saved_register(&cs("var_s8")), None);
        assert_eq!(saved_register(&cs("var_s0_x")), None);
        assert_eq!(saved_register(&cs("temp_v0")), None);
    }
}
