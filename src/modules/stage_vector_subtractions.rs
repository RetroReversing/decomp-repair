//! Stage consecutive word-vector subtractions when the target reuses one register.
use std::collections::BTreeSet;

use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{finditer, group, re, re_m, span, Edit};
use super::wave6m_util::decode_rows;
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_vector_subtractions";
type Text = Vec<char>;
type Row = (Text, Text, Text);

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "rows", "header"],
    order: 119,
    lanes: &["local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

fn words(insn: &str) -> Vec<&str> {
    insn.split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
        .filter(|word| !word.is_empty())
        .collect()
}

fn store(insn: &str, reg: &str) -> Option<i128> {
    let args = words(insn);
    let ["sw", value, address] = args.as_slice() else {
        return None;
    };
    if *value != reg {
        return None;
    }
    let offset = address.strip_suffix("($sp)")?;
    if offset.is_empty() {
        Some(0)
    } else {
        integer(&cs(offset))
    }
}

/// Each call is assigned one observation, so an unrecognized call cannot shift later sites.
fn observations(side: &[String], callee: &str) -> Vec<Option<bool>> {
    side.iter()
        .enumerate()
        .filter_map(|(index, line)| {
            let args = words(line);
            (args.as_slice() == ["jal", callee]).then(|| {
                let before = &side[index.saturating_sub(12)..index];
                let arithmetic: Vec<_> = before.iter().enumerate().filter_map(|(position, line)| {
                    let args = words(line);
                    let ["subu", output, lhs, rhs] = args.as_slice() else {
                        return None;
                    };
                    (*output == *lhs && *lhs != *rhs).then_some((position, *output))
                }).collect();
                let [(first, x), (second, y)] = arithmetic.as_slice() else {
                    return None;
                };
                let offset_x = before[first + 1..].iter().find_map(|line| store(line, x))?;
                let offset_y = before[second + 1..].iter()
                    .chain(side.get(index + 1))
                    .find_map(|line| store(line, y))?;
                if offset_y != offset_x + 4
                    || !before.iter().any(|line| store(line, "$zero") == Some(offset_x + 8))
                {
                    return None;
                }
                Some(x == y)
            })
        })
        .collect()
}

pub fn variants(source: &[char], name: &[char], rows: &[Row], header: &[char]) -> Vec<(Text, Text)> {
    if rows.is_empty() {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let edit_pattern = re_m(&format!(concat!(
        r"(?x)^([ \t]*)(?P<p>{i})->z[ \t]*=[ \t]*0;\r?\n",
        r"[ \t]*(?P=p)->x[ \t]*(?:-=[ \t]*|=[ \t]*(?P=p)->x[ \t]*-[ \t]*)(?P<c>{i})->x;\r?\n",
        r"[ \t]*(?P=p)->y[ \t]*(?:-=[ \t]*|=[ \t]*(?P=p)->y[ \t]*-[ \t]*)(?P=c)->y;\r?\n",
        r"[ \t]*(?P<f>{i})\([ \t]*&(?P=p)->x,[ \t]*&(?P=p)->x[ \t]*\);"
    ), i = IDENT));
    let hits = finditer(&edit_pattern, &part.clean, part.opening + 1, part.end);
    if hits.is_empty() {
        return vec![];
    }
    let calc_side = |side| rows.iter().map(|row| if side == 1 { &row.1 } else { &row.2 })
        .filter(|line| !line.is_empty()).map(|line| text(line)).collect::<Vec<_>>();
    let target = calc_side(1);
    let compiled = calc_side(2);
    let callees: BTreeSet<_> = hits.iter().map(|hit| text(group(&part.clean, hit, 4))).collect();
    let taken = format!("{}\n{}", text(source), text(header));
    let Some(temp) = ["component", "word_component", "vector_component"].into_iter()
        .find(|temp| re(&format!(r"\b{temp}\b")).search(&cs(&taken), 0).is_none())
    else {
        return vec![];
    };
    let mut changes: Vec<Edit> = vec![];
    for callee in callees {
        let expected = observations(&target, &callee);
        let actual = observations(&compiled, &callee);
        let sites: Vec<_> = hits.iter().filter(|hit| text(group(&part.clean, hit, 4)) == callee).collect();
        if sites.len() != expected.len() || sites.len() != actual.len() {
            continue;
        }
        for ((site, expected), actual) in sites.into_iter().zip(expected).zip(actual) {
            if expected != Some(true) || actual != Some(false) {
                continue;
            }
            let work = text(group(&part.clean, site, 2));
            let origin = text(group(&part.clean, site, 3));
            let work_type = re_m(&format!(r"^[ \t]*struct[ \t]+({IDENT})[ \t]*\*[ \t]*{work}[ \t]*="));
            let declarations = finditer(&work_type, &part.clean, part.opening + 1, span(site, 0).0);
            let Some(declaration) = declarations.last() else {
                continue;
            };
            let tag = text(group(&part.clean, declaration, 1));
            let camera_type = re_m(&format!(r"^[ \t]*const[ \t]+struct[ \t]+{tag}[ \t]*\*[ \t]*{origin}[ \t]*;"));
            let layout = re(&format!(r"\bstruct\s+{tag}\s*\{{\s*s32\s+x\s*,\s*y\s*,\s*z\s*;\s*\}}"));
            if finditer(&camera_type, &part.clean, span(declaration, 0).1, span(site, 0).0).is_empty()
                || layout.search(&part.clean, 0).is_none() && layout.search(header, 0).is_none()
                || work == origin
            {
                continue;
            }
            let indent = text(group(&part.clean, site, 1));
            let (_, finish) = span(site, 0);
            // The final call establishes the word-vector use but its text is left intact.
            let start = span(site, 0).0;
            let replacement = format!(
                "{indent}{work}->z = 0;\n{indent}{{\n{indent}s32 {temp} = {work}->x;\n\
                 {indent}{temp} -= {origin}->x;\n{indent}{work}->x = {temp};\n\
                 {indent}{temp} = {work}->y;\n{indent}{temp} -= {origin}->y;\n\
                 {indent}{work}->y = {temp};\n{indent}}}\n{indent}{callee}(&{work}->x, &{work}->x);"
            );
            changes.push((start, finish, cs(&replacement)));
        }
    }
    if changes.is_empty() {
        vec![]
    } else {
        changes.sort_by_key(|&(start, _, _)| start);
        vec![(cs(FAMILY), edit(source, &changes))]
    }
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "stage_vector_subtractions.variants" {
        return None;
    }
    Some(list(
        &variants(&text(args[0]), &text(args[1]), &decode_rows(args[2]), &text(args[3])),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "void project(void) {
struct Delta { s32 x, y, z; } current;
struct Delta *work = &current;
const struct Delta *origin;
origin = snapshot();
work->z = 0;
work->x = work->x - origin->x;
work->y -= origin->y;
normalize(&work->x, &work->x);
}";

    fn evidence() -> Vec<Row> {
        [
            ("sw $zero, 0x18($sp)", "sw $zero, 0x18($sp)"),
            ("subu $v0, $v0, $a2", "subu $v0, $v0, $a2"),
            ("sw $v0, 0x10($sp)", "sw $v0, 0x10($sp)"),
            ("subu $v0, $v0, $a3", "subu $v1, $v1, $a3"),
            ("jal normalize", "jal normalize"),
            ("sw $v0, 0x14($sp)", "sw $v1, 0x14($sp)"),
        ]
        .iter()
        .map(|(target, candidate)| (cs(" "), cs(target), cs(candidate)))
        .collect()
    }

    #[test]
    fn reuses_one_word_component() {
        let result = variants(&cs(SOURCE), &cs("project"), &evidence(), &[]);
        assert_eq!(result.len(), 1);
        let source = text(&result[0].1);
        assert!(source.contains(
            "s32 component = work->x;\ncomponent -= origin->x;\nwork->x = component;\ncomponent = work->y;"
        ));
    }

    #[test]
    fn requires_matching_stack_and_word_fields() {
        let mut different_slot = evidence();
        different_slot[5].2 = cs("sw $v1, 0x20($sp)");
        assert!(variants(&cs(SOURCE), &cs("project"), &different_slot, &[]).is_empty());
        let halfwords = SOURCE.replace("s32 x, y, z;", "s16 x, y, z;");
        assert!(variants(&cs(&halfwords), &cs("project"), &evidence(), &[]).is_empty());
    }
}
