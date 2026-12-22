//! Rust-only repair: inside `if (i == K) { .. }` in a loop over `i`, the elements `[K]` read and written as `[i]`.
//!
//! CSE substitutes K from the branch's equivalence, so the same element is read, but the addresses are formed after
//! loop.c has hoisted them into saved registers, where a literal `[K]` folds them into the frame and symbol offsets
//! (a 602-instruction N64 menu setup under SN GCC 2.7.2, 4374 -> 3245). A rule cannot say it: any number of
//! subscripts inside the guard's balanced braces.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, slice, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;

const FAMILY: &str = "equality_guard_index";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 166,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn number(t: &[char]) -> Option<u64> {
    let t: String = t.iter().collect();
    match t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => t.parse().ok(),
    }
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    // (array text, edit)
    let mut found: Vec<(String, Edit)> = vec![];
    let guard = re(r"\bif\s*\(\s*([A-Za-z_]\w*)\s*==\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\{");
    let subscript = re(r"([A-Za-z_][\w.]*)\s*\[\s*(0[xX][0-9A-Fa-f]+|\d+)\s*\]");
    for hit in finditer(&guard, clean, part.opening, part.end) {
        let counter: String = group(clean, &hit, 1).iter().collect();
        let value = number(group(clean, &hit, 2));
        let steps = re(&format!(r"\bfor\s*\(\s*{counter}\s*=|(?<![\w.>]){counter}\s*(?:\+\+|\+=)|\+\+\s*{counter}\b"));
        if steps.search(slice(clean, part.opening, part.end), 0).is_none() {
            continue;
        }
        let open = hit[1].unwrap() - 1;
        let Some(end) = close(clean, open, '{', '}') else { continue };
        for one in finditer(&subscript, clean, open, end) {
            if number(group(clean, &one, 2)) == value && value.is_some() {
                let array: String = group(clean, &one, 1).iter().collect();
                found.push((array, (one[4].unwrap(), one[5].unwrap(), cs(&counter))));
            }
        }
    }
    if found.is_empty() {
        return vec![];
    }
    let all: Vec<Edit> = found.iter().map(|(_, e)| e.clone()).collect();
    let mut out = vec![(cs(FAMILY), edit(source, &all))];
    let mut arrays: Vec<&String> = vec![];
    for (array, _) in &found {
        if !arrays.contains(&array) {
            arrays.push(array);
        }
    }
    if arrays.len() > 1 {
        for array in arrays.iter().take(8) {
            let some: Vec<Edit> = found.iter().filter(|(a, _)| a == *array).map(|(_, e)| e.clone()).collect();
            out.push((cs(FAMILY), edit(source, &some)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "equality_guard_index.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subscripts_under_the_guard_take_the_counter() {
        let src = "void f(void) {\n    s32 i;\n    for (i = 0; i < 20; i++) {\n        if (i == 18) {\n            D[18].b = g(e[0x12].a, e[3].a);\n        }\n        h(D[18].b);\n    }\n}\n";
        let out = variants(&cs(src), &cs("f"));
        let all: String = out[0].1.iter().collect();
        assert!(all.contains("D[i].b = g(e[i].a, e[3].a);") && all.contains("h(D[18].b);"), "{all}");
        assert_eq!(out.len(), 3);
    }
}
