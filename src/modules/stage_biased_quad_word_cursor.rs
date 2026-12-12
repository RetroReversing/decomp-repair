//! Name the biased halfword cursor used for repeated reads of a quad record.
use std::collections::BTreeSet;

use super::c_scan::enclosing_block;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{jumps_stay_in_arm, switch_arms};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stage_biased_quad_word_cursor";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 129,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "indices[4], texture[4]") || !contains(source, "->indices[3]") {
        return vec![];
    }
    let Some(function) = view(source, name) else {
        return vec![];
    };
    let clean = &function.clean;
    let start = function.opening;
    let end = function.end;
    let layout = re(&format!(
        r"\btypedef\s+struct\s*\{{\s*u16\s+indices\[4\]\s*,\s*texture\[4\]\s*;\s*\}}\s*({IDENT})\s*;"
    ));
    let structs = finditer(&layout, clean, 0, start);
    let [shape] = structs.as_slice() else {
        return vec![];
    };
    let shape = spelling(group(clean, shape, 1));
    let Some(arms) = switch_arms(clean, start, end) else {
        return vec![];
    };
    let loop_head = re_m(&format!(
        r"^([ \t]*)do \{{\r?\n[ \t]*{IDENT} = \(\(\({shape} \*\)({IDENT})\)->indices\[3\] & 0xFFF\) \* 0xC;"
    ));
    let declaration_name = "faceWords";
    if re(r"\bfaceWords\b").search(clean, 0).is_some() {
        return vec![];
    }

    let mut proposals = Vec::new();
    let mut scoped = Vec::new();
    for arm in &arms {
        let heads = finditer(&loop_head, clean, arm.0, arm.1);
        let [head] = heads.as_slice() else { continue };
        let base = spelling(group(clean, head, 2));
        if address_taken(function.body(), &cs(&base)) {
            continue;
        }
        let declaration = re_m(&format!(r"^([ \t]*)u8 \*{base};\r?\n"));
        let declarations = finditer(&declaration, clean, start, arm.0);
        let [before] = declarations.as_slice() else {
            continue;
        };
        let (decl, declare_at) = span(before, 0);
        if enclosing_block(clean, decl as isize, start as isize) != Some(start as isize) {
            continue;
        }
        let line_begin = span(head, 0).0;
        let Some(loop_brace) = clean[line_begin..span(head, 0).1]
            .iter()
            .position(|&ch| ch == '{')
        else {
            continue;
        };
        let open = line_begin + loop_brace;
        let Some(close_loop) = close(clean, open, '{', '}') else {
            continue;
        };
        let Some(insert_line) = clean[open..].iter().position(|&ch| ch == '\n') else {
            continue;
        };
        let insertion = open + insert_line + 1;
        let loop_body = &clean[insertion..close_loop];
        if contains(loop_body, "calculateProjectionScale(")
            || contains(loop_body, "projectRelative(")
        {
            continue;
        }
        let access = re(&format!(
            r"\(\({shape} \*\){base}\)->(indices|texture)\[([0-3])\]"
        ));
        let reads = finditer(&access, clean, insertion, close_loop);
        let advance = re_m(&format!(r"^[ \t]*{base} \+= 0x10;\r?$"));
        let advances = finditer(&advance, clean, insertion, close_loop);
        let [step] = advances.as_slice() else {
            continue;
        };
        let advance_at = span(step, 0).0;
        let mutations = re(&format!(
            r"\b{base}\s*(?:(?:<<|>>|[+*/%&|^-])?=(?!=)|\+\+|--)"
        ));
        let prefix_increment = re(&format!(r"(?:\+\+|--)\s*{base}\b"));
        if reads.len() < 8
            || mutations.search(&clean[insertion..advance_at], 0).is_some()
            || prefix_increment
                .search(&clean[insertion..advance_at], 0)
                .is_some()
            || !jumps_stay_in_arm(
                clean,
                start,
                end,
                &arms,
                &BTreeSet::new(),
                *arm,
                &[(insertion, advance_at)],
            )
        {
            continue;
        }

        let indentation = spelling(group(clean, before, 1));
        let loop_indent = spelling(group(clean, head, 1));
        let mut edits = vec![
            (
                declare_at,
                declare_at,
                cs(&format!("{indentation}const u16 *{declaration_name};\n")),
            ),
            (
                insertion,
                insertion,
                cs(&format!(
                    "{loop_indent}{declaration_name} = (const u16 *){base} + 5;\n"
                )),
            ),
        ];
        let mut texture_fields = BTreeSet::new();
        let write = re(r"^\s*(?:(?:<<|>>|[+*/%&|^-])?=(?!=)|\+\+|--)");
        for hit in &reads {
            let (a, b) = span(hit, 0);
            if a >= advance_at || write.search(&clean[b..close_loop], 0).is_some() {
                edits.clear();
                break;
            }
            let index = i32::from(group(clean, hit, 2)[0] as u8 - b'0');
            let texture = group(clean, hit, 1) == cs("texture");
            if texture {
                texture_fields.insert(index);
            } else if index == 0 {
                // Keep the separately based first index and its signed spelling.
                continue;
            }
            let biased_index = index + if texture { -1 } else { -5 };
            edits.push((a, b, cs(&format!("{declaration_name}[{biased_index}]"))));
        }
        if !edits.is_empty() && texture_fields.len() == 4 {
            proposals.push((cs(FAMILY), edit(source, &edits)));
            let Some(arm_line) = clean[arm.0..].iter().position(|&ch| ch == '\n') else {
                continue;
            };
            let arm_declaration = arm.0 + arm_line + 1;
            if clean[arm.0 + 1..arm_declaration]
                .iter()
                .all(|ch| ch.is_whitespace())
            {
                edits[0].0 = arm_declaration;
                edits[0].1 = arm_declaration;
                scoped.push(edits);
            }
        }
    }
    proposals.truncate(4);
    if (2..=4).contains(&scoped.len()) {
        let edits: Vec<_> = scoped.into_iter().flatten().collect();
        proposals.push((cs(FAMILY), edit(source, &edits)));
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_biased_quad_word_cursor.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = concat!(
        "typedef struct { u16 indices[4], texture[4]; } Quad;\n",
        "void f(int kind) {\nu8 *face;\nswitch (kind) {\ncase 1:\n{\ndo {\n",
        "last = (((Quad *)face)->indices[3] & 0xFFF) * 0xC;\n",
        "beforeLast = ((Quad *)face)->indices[2];\n",
        "first = ((Quad *)face)->indices[0];\n",
        "second = ((Quad *)face)->indices[1];\n",
        "a = ((Quad *)face)->texture[0];\n",
        "b = ((Quad *)face)->texture[1];\n",
        "c = ((Quad *)face)->texture[2];\n",
        "d = ((Quad *)face)->texture[3];\n",
        "face += 0x10;\n} while (more());\n}\nbreak;\n}\n}",
    );

    #[test]
    fn uses_one_biased_halfword_cursor_without_touching_the_first_index() {
        let children = variants(&cs(SOURCE), &cs("f"));
        assert_eq!(children.len(), 1);
        let result = spelling(&children[0].1);
        assert!(result.contains("const u16 *faceWords;"));
        assert!(result.contains("faceWords = (const u16 *)face + 5;"));
        assert!(result.contains("last = (faceWords[-2] & 0xFFF) * 0xC;"));
        assert!(result.contains("first = ((Quad *)face)->indices[0];"));
        assert!(result.contains("d = faceWords[2];"));
    }

    #[test]
    fn rejects_moving_the_input_base_and_writes_through_the_quad() {
        let moved = SOURCE.replace("beforeLast =", "++face;\nbeforeLast =");
        let assigned = SOURCE.replace(
            "c = ((Quad *)face)->texture[2];",
            "((Quad *)face)->texture[2] = c;",
        );
        assert!(variants(&cs(&moved), &cs("f")).is_empty());
        assert!(variants(&cs(&assigned), &cs("f")).is_empty());
    }
}
