//! Copy a guarded byte into the selector before the bitwise boolean assignment.
//!
//! Some MIPS GCC builds expand the first comparison into the destination of a
//! bitwise conjunction. Mentioning the selector in the second comparison
//! leaves both comparison results in scratch registers until the AND.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::BTreeMap;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "guarded_boolean_selector",
    families: &["guarded_boolean_selector"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let body = part.body();
    let pattern = re_m(&format!(
        r"^[ \t]*({IDENT})[ \t]*=[ \t]*{IDENT}[ \t]*&[ \t]*(?:0[xX][fF][fF]|255);\s*if\s*\(\s*\1\s*!=\s*0\s*\)\s*\{{[ \t]*\n([ \t]*)(\1\s*=\s*\1\s*\^\s*1\s*;)[ \t]*\n[ \t]*({IDENT})\s*=\s*([^;\n]+?)[ \t]*&[ \t]*(\(\s*\1\s*==\s*0\s*\))[ \t]*;"
    ));
    let mut per_guard: BTreeMap<String, Vec<Edit>> = BTreeMap::new();
    for hit in finditer(&pattern, clean, part.opening + 1, part.end) {
        let capture = |n| group(clean, &hit, n).iter().collect::<String>();
        let guard = capture(1);
        let destination = capture(4);
        let first_comparison = group(clean, &hit, 5);
        let destination_word = re(&format!(r"\b{destination}\b"));
        let guard_word = re(&format!(r"\b{guard}\b"));
        let bare_local = |name: &str| {
            re_m(&format!(r"^[ \t]*s32[ \t]+{name}[ \t]*;"))
                .find_all(body)
                .len()
                == 1
        };
        if guard == destination
            || !bare_local(&guard)
            || !bare_local(&destination)
            || re(&format!(r"(?<!&)&\s*{destination}\b"))
                .search(body, 0)
                .is_some()
            || guard_word.search(first_comparison, 0).is_some()
            || destination_word.search(first_comparison, 0).is_some()
        {
            continue;
        }

        let (xor_start, xor_end) = span(&hit, 3);
        let (test_start, test_end) = span(&hit, 6);
        let edits = per_guard.entry(guard.clone()).or_default();
        edits.push((xor_start, xor_end, cs(&format!("{destination} = {guard};"))));
        edits.push((test_start, test_end, cs(&format!("({destination} == 1)"))));
    }

    per_guard
        .iter()
        .filter(|(guard, edits)| {
            // No other statement may observe the omitted XOR. Each match
            // uses the guard five times, and the declaration uses it once.
            let mentions = re(&format!(r"\b{guard}\b")).find_all(body).len();
            mentions == 1 + (edits.len() / 2) * 5
        })
        .take(6)
        .map(|(_, edits)| (cs(REPAIR_META.module), edit(source, edits)))
        .collect()
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_boolean_selector.variants" => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| {
                tuple(&[s(family), s(child)])
            }))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void visit(u32 a, u32 b) {
    s32 guard;
    s32 selector;
    guard = a & 0xFF;
    if (guard != 0) {
        guard = guard ^ 1;
        selector = (((read() >> 1) & 3) == 2) & (guard == 0);
        select_a(selector);
    }
    guard = b & 255;
    if (guard != 0) {
        guard = guard ^ 1;
        selector = (((read() >> 3) & 3) == 2) & (guard == 0);
        select_b(selector);
    }
}";

    #[test]
    fn copies_each_guard_before_computing_the_selector() {
        let children = variants(&cs(SOURCE), &cs("visit"));
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert_eq!(child.matches("selector = guard;").count(), 2);
        assert_eq!(child.matches("& (selector == 1)").count(), 2);
        assert!(!child.contains("guard ^ 1"));
    }

    #[test]
    fn skips_a_guard_that_is_read_after_the_selector() {
        let input = SOURCE.replace("select_a(selector);", "select_a(selector, guard);");
        assert!(variants(&cs(&input), &cs("visit")).is_empty());
    }
}
