//! Read a signed face run count directly into the loop's saved counter.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::reuse_disjoint_color_scalar::{arm_at, jumps_stay_in_arm, switch_arms};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "retain_signed_face_run_count";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 130,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(chars: &[char]) -> String {
    chars.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "s16 *, 2)") || !contains(source, " += 4;") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let (start, end) = (function.opening, function.end);
    let mut definitions = spelling(header);
    definitions.push('\n');
    definitions.push_str(&spelling(&clean[..start]));
    let matches: Vec<_> = definitions
        .lines()
        .filter(|line| line.contains("define M2C_FIELD"))
        .collect();
    if matches.is_empty()
        || matches.iter().any(|line| line.trim() != FIELD)
        || definitions
            .lines()
            .any(|line| line.contains("undef M2C_FIELD"))
    {
        return vec![];
    }
    let Some(mut arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    arms.extend(unbraced_arms(clean, start, end));
    let incoming_count = re_m(&format!(
        r"^([ \t]*)({IDENT}) = (M2C_FIELD\(({IDENT}), s16 \*, 2\));\r?\n[ \t]*\4 \+= 4;\r?\n[ \t]*({IDENT}) = \(u32\) \2;\r?\n"
    ));
    let quad_cursor = re_m(&format!(r"^[ \t]*{IDENT} = \(const u16 \*\){IDENT} \+ 5;$"));
    let triangle_cursor = re_m(&format!(
        r"^[ \t]*const u16 \*{IDENT} = \(\(const {IDENT} \*\){IDENT}\)->encoded \+ 3;$"
    ));
    let mut out = Vec::new();
    let mut quad = Vec::new();
    let mut triangle = Vec::new();
    for hit in finditer(&incoming_count, clean, start, end) {
        let (lo, hi) = span(&hit, 0);
        let Some(arm) = arm_at(&arms, lo) else {
            continue;
        };
        let indent = spelling(group(clean, &hit, 1));
        let temporary = spelling(group(clean, &hit, 2));
        let field = spelling(group(clean, &hit, 3));
        let cursor = spelling(group(clean, &hit, 4));
        let count = spelling(group(clean, &hit, 5));
        if count == cursor
            || count == temporary
            || cursor == temporary
            || address_taken(function.body(), &cs(&cursor))
            || address_taken(function.body(), &cs(&count))
        {
            continue;
        }
        let declaration = re_m(&format!(r"^[ \t]*s32 {temporary};\r?\n"));
        let declarations = finditer(&declaration, clean, start, arm.0);
        let [decl] = declarations.as_slice() else {
            continue;
        };
        let (decl_start, decl_end) = span(decl, 0);
        let local = re_m(&format!(r"^[ \t]*u32 {count};\r?$"));
        let locals = finditer(&local, clean, start, arm.0);
        let [saved] = locals.as_slice() else { continue };
        let saved_start = span(saved, 0).0;
        let byte_cursor = re_m(&format!(r"^[ \t]*u8 \*{cursor};\r?$"));
        let cursors = finditer(&byte_cursor, clean, start, arm.0);
        let [cursor_decl] = cursors.as_slice() else {
            continue;
        };
        let cursor_at = span(cursor_decl, 0).0;
        if enclosing_block(clean, cursor_at as isize, start as isize) != Some(start as isize) {
            continue;
        }
        let temporary_token = re(&format!(r"\b{temporary}\b"));
        if finditer(&temporary_token, clean, start, end).len() != 4
            || enclosing_block(clean, decl_start as isize, start as isize) != Some(start as isize)
            || enclosing_block(clean, saved_start as isize, start as isize) != Some(start as isize)
        {
            continue;
        }
        let guard = re_m(&format!(
            r"^[ \t]*if \(({temporary} > 0)\) \{{\r?\n[ \t]*do \{{\r?\n"
        ));
        let tests = finditer(&guard, clean, hi, arm.1);
        let [test] = tests.as_slice() else { continue };
        let (test_start, test_end) = span(test, 1);
        let slot_token = re(&format!(r"\b{count}\b"));
        let straight = re(r"\b(?:goto|return|break|continue|if|while|for|switch)\b|[{}:]");
        if slot_token.search(&clean[hi..test_start], 0).is_some()
            || straight.search(&clean[hi..span(test, 0).0], 0).is_some()
            || !jumps_stay_in_arm(
                clean,
                start,
                end,
                &arms,
                &BTreeSet::new(),
                arm,
                &[(lo, test_end)],
            )
        {
            continue;
        }
        let edits = vec![
            (decl_start, decl_end, vec![]),
            (
                lo,
                hi,
                cs(&format!(
                    "{indent}{count} = (u32)({field});\n{indent}{cursor} += 4;\n"
                )),
            ),
            (test_start, test_end, cs(&format!("(s32){count} > 0"))),
        ];
        out.push((cs(FAMILY), edit(source, &edits)));
        if !finditer(&quad_cursor, clean, test_end, arm.1).is_empty() {
            quad.push(edits);
        } else if !finditer(&triangle_cursor, clean, test_end, arm.1).is_empty() {
            triangle.push(edits);
        }
    }
    let mut combined = vec![];
    for group in [quad, triangle] {
        if group.len() != 2 {
            continue;
        }
        let edits: Vec<Edit> = group.into_iter().flatten().collect();
        out.push((cs(FAMILY), edit(source, &edits)));
        combined.extend(edits);
    }
    if combined.len() == 12 {
        out.push((cs(FAMILY), edit(source, &combined)));
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "retain_signed_face_run_count.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &text(args[2])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "void f(int kind) {\nu8 *cursor;\nu32 saved;\ns32 count;\n",
        "switch (kind) {\ncase 1:\n{\n",
        "count = M2C_FIELD(cursor, s16 *, 2);\ncursor += 4;\nsaved = (u32) count;\n",
        "localFlags = tag & 0x60;\nif (count > 0) {\ndo {\nuse(cursor);\n",
        "} while (--saved > 0);\n}\n}\nbreak;\n}\n}",
    );

    #[test]
    fn retains_the_header_count_with_its_signed_entry_check() {
        let children = variants(&cs(SOURCE), &cs("f"), &cs(FIELD));
        assert_eq!(children.len(), 1);
        let result = spelling(&children[0].1);
        assert!(result.contains("saved = (u32)(M2C_FIELD(cursor, s16 *, 2));\ncursor += 4;"));
        assert!(result.contains("if ((s32)saved > 0)"));
        assert!(!result.contains("s32 count;"));
        let volatile_cursor = SOURCE.replace("u8 *cursor;", "u8 *volatile cursor;");
        let count_used = SOURCE.replace("use(cursor);", "use(cursor, count);");
        for bad in [volatile_cursor, count_used] {
            assert!(variants(&cs(&bad), &cs("f"), &cs(FIELD)).is_empty());
        }
    }
}
