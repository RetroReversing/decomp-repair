//! Preserve a copied loop-entry value by reusing the test local after the loop.
//!
//! For some MIPS GCC builds, CSE makes the longer-lived loop carrier canonical
//! and removes the entry copy. A separate entry test local can share the
//! epilogue's zero-word stores, giving both values distinct lifetimes.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "loop_entry_copy_lifetime",
    families: &["loop_entry_copy_lifetime"],
    needs: &["source", "name"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FIELD_MACRO: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";
const MAX_CHILDREN: usize = 8;

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let prefix = &clean[..part.opening];
    let macro_definition = cs(FIELD_MACRO);
    if !prefix
        .split(|&ch| ch == '\n')
        .any(|line| line == macro_definition)
        || prefix
            .split(|&ch| ch == '\n')
            .filter(|line| {
                re(r"^\s*#\s*(?:define|undef)\s+M2C_FIELD\b")
                    .match_at(line, 0)
                    .is_some()
            })
            .count()
            != 1
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
    {
        return vec![];
    }

    let Some(local) = ["entryValue", "loopEntryValue"]
        .into_iter()
        .find(|name| re(&format!(r"\b{name}\b")).search(clean, 0).is_none())
    else {
        return vec![];
    };
    let shifted = r"\(s32\)\s*\(\s*\(u32\)\s*\w+\s*<<\s*(?:16|0[xX]10)\s*\)";
    let entry = re_m(&format!(
        r"^([ \t]+)({IDENT})\s*=\s*({shifted})\s*;\s*while\s*\(\s*(\(\s*\2\s*>>\s*(?:16|0[xX]10)\s*\)\s*!=\s*(-?(?:0[xX][0-9A-Fa-f]+|[0-9]+)))\s*\)\s*\{{"
    ));
    let zero_store = re_m(&format!(
        r"^([ \t]+)M2C_FIELD\(\s*{IDENT}\s*,\s*s32\s*\*\s*,\s*(?:0[xX][0-9A-Fa-f]+|[0-9]+)\s*\)\s*=\s*(0)\s*;"
    ));

    let mut children = Vec::new();
    for head in finditer(&entry, clean, part.opening + 1, part.end) {
        let (start, end) = span(&head, 0);
        if !standalone(clean, start) {
            continue;
        }
        let Some(loop_end) = close(clean, end - 1, '{', '}') else {
            continue;
        };
        let capture = |n| group(clean, &head, n).iter().collect::<String>();
        let indent = capture(1);
        let carrier = capture(2);
        let value = capture(3);
        let condition = capture(4);
        let sentinel = capture(5);
        let declaration = re(&format!(r"\bs32\s+{carrier}\s*;"));
        if declaration
            .search(&clean[part.opening + 1..start], 0)
            .is_none()
        {
            continue;
        }
        let new_head = cs(&format!(
            "{indent}{local} = {value};\n{indent}{carrier} = {local};\n{indent}{local} >>= 16;\n{indent}if ({local} != {sentinel}) {{ do {{"
        ));
        let new_tail = cs(&format!("}} while ({condition}); }}"));
        for store in finditer(&zero_store, clean, loop_end, part.end) {
            let (store_start, _) = span(&store, 0);
            if !standalone(clean, store_start) {
                continue;
            }
            let (zero_start, zero_end) = span(&store, 2);
            let indent: String = group(clean, &store, 1).iter().collect();
            let rewrite = edit(
                source,
                &[
                    (
                        part.opening + 1,
                        part.opening + 1,
                        cs(&format!("\n    s32 {local};")),
                    ),
                    (start, end, new_head.clone()),
                    (loop_end - 1, loop_end, new_tail.clone()),
                    (
                        store_start,
                        store_start,
                        cs(&format!("{indent}{local} = 0;\n")),
                    ),
                    (zero_start, zero_end, cs(local)),
                ],
            );
            children.push((cs(REPAIR_META.module), rewrite));
            if children.len() == MAX_CHILDREN {
                return children;
            }
        }
    }
    children
}

fn standalone(source: &[char], start: usize) -> bool {
    matches!(
        source[..start].iter().rev().find(|c| !c.is_whitespace()),
        Some(';' | '{' | '}')
    )
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_entry_copy_lifetime.variants" => {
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

    const LOOP: &str = "
void visit(void) {
    s32 shifted;
    index = first;
    shifted = (s32)((u32)index << 16);
    while ((shifted >> 16) != -2) {
        visit_row(shifted >> 16);
        index = next(index);
        shifted = (s32)((u32)index << 16);
    }
    M2C_FIELD(command, s32 *, 4) = 0;
}";

    #[test]
    fn carries_an_entry_copy_and_reuses_the_test_local_for_the_word_store() {
        let source = format!("{FIELD_MACRO}\n{LOOP}");
        let children = variants(&cs(&source), &cs("visit"));
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("shifted = entryValue;\n    entryValue >>= 16;"));
        assert!(child.contains("if (entryValue != -2) { do {"));
        assert!(child.contains("} while ((shifted >> 16) != -2); }"));
        assert!(child.contains("entryValue = 0;\n    M2C_FIELD(command, s32 *, 4) = entryValue;"));
    }

    #[test]
    fn skips_a_store_controlled_by_an_unbraced_if() {
        let loop_with_guard = LOOP.replace("    M2C_FIELD", "    if (skip)\n        M2C_FIELD");
        let source = format!("{FIELD_MACRO}\n{loop_with_guard}");
        assert!(variants(&cs(&source), &cs("visit")).is_empty());
    }
}
