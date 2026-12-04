//! Duplicate a local store across an independent signed negation. Legacy GCC
//! can retain the first store and still allocate separate negation registers.
use super::csource::blank;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, group, re, re_m, span};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "stage_negation_stack_store";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 169,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn enclosing_blocks(prefix: &[char]) -> Vec<usize> {
    let mut blocks = Vec::new();
    for (at, ch) in prefix.iter().enumerate() {
        match ch {
            '{' => blocks.push(at),
            '}' => {
                blocks.pop();
            }
            _ => {}
        }
    }
    blocks
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let body = part.body();
    let context = [blank(header), vec!['\n'], part.clean.clone()].concat();
    if re(r"\b(?:goto|asm|__asm|__asm__)\b")
        .search(&context, 0)
        .is_some()
    {
        return vec![];
    }
    let shape = re_m(&format!(
        r"^([ \t]+)({IDENT})[ \t]*=[ \t]*({IDENT})->({IDENT});[ \t]*\n[ \t]+({IDENT})[ \t]*=[ \t]*-[ \t]*({IDENT});[ \t]*\n[ \t]+do[ \t]*\{{[ \t]*(({IDENT})(?:\.({IDENT}))?\[0\])[ \t]*=[ \t]*({IDENT});[ \t]*\}}[ \t]*while[ \t]*\(0\);"
    ));
    let defines = re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})")).find_all(&context);
    let mut output = Vec::new();
    for hit in shape.find_all(body) {
        let get = |index: usize| match (hit[index * 2], hit[index * 2 + 1]) {
            (Some(start), Some(end)) => &body[start..end],
            _ => &[],
        };
        let dst: String = get(8).iter().collect();
        let field: String = get(9).iter().collect();
        let value: String = get(10).iter().collect();
        if get(6) != get(10)
            || [get(2), get(3), get(5), get(8)].contains(&get(10))
            || get(2) == get(5)
            || defines.iter().any(|def| {
                let name = group(&context, def, 1);
                name == cs("s32") || (2..=10).any(|i| name == get(i))
            })
        {
            continue;
        }
        let prefix = &body[..span(&hit, 0).0];
        // The destination has never escaped or been accessed. Require a visible,
        // unqualified local array, directly or as a member of a plain local union.
        if !matches!(
            prefix.iter().rev().find(|ch| !ch.is_whitespace()),
            Some(';' | '{')
        ) {
            continue;
        }
        let blocks = enclosing_blocks(prefix);
        if blocks.iter().any(|&opening| {
            !re(r"\bdo[ \t]*\Z").search(&prefix[..opening], 0).is_some()
                || close(body, opening, '{', '}').is_none_or(|end| {
                    re(r"\A\s*while\s*\(\s*0\s*\)\s*;")
                        .search(&body[end..], 0)
                        .is_none()
                })
        }) {
            continue;
        }
        let visible = |at| blocks.starts_with(&enclosing_blocks(&prefix[..at]));
        let name_uses = re(&format!(r"\b{dst}\b")).find_all(prefix);
        let size = r"[1-9][0-9]*";
        let ty = r"(?:int|s32)";
        let decl = if field.is_empty() {
            format!(r"^[ \t]*{ty}[ \t]+{dst}\[{size}\];[ \t]*$")
        } else {
            let member = format!(r"{ty}[ \t]+{field}\[{size}\];");
            let other = r"(?:int|s32|float|f32)[ \t]+[A-Za-z_]\w*\[[1-9][0-9]*\];";
            format!(
                r"^[ \t]*union[ \t]*\{{[ \t]*(?:{other}[ \t]*)*{member}[ \t]*(?:{other}[ \t]*)*\}}[ \t]*{dst};[ \t]*$"
            )
        };
        let Some(declaration) = re_m(&decl).search(prefix, 0) else {
            continue;
        };
        if name_uses.len() != 1 || !visible(span(&declaration, 0).0) {
            continue;
        }
        // A local scalar is needed so the intervening field load and negation
        // cannot modify the source value of the duplicated assignment.
        let scalars = re_m(&format!(
            r"^[ \t]*{ty}[ \t]+(?:{IDENT}[ \t]*,[ \t]*)*{value}(?:[ \t]*,[ \t]*{IDENT})*;"
        ));
        let Some(scalar) = scalars.search(prefix, 0) else {
            continue;
        };
        let value_uses = re(&format!(r"\b{value}\b")).find_all(prefix);
        let initialized = re_m(&format!(r"^[ \t]*{value}[ \t]*=[^;{{}}\n]+;[ \t\n]*\Z"));
        if !visible(span(&scalar, 0).0)
            || value_uses.len() != 2
            || initialized.search(prefix, 0).is_none_or(|assignment| {
                !matches!(
                    prefix[..span(&assignment, 0).0]
                        .iter()
                        .rev()
                        .find(|ch| !ch.is_whitespace()),
                    Some(';' | '{')
                )
            })
        {
            continue;
        }
        let at = part.opening + 1 + span(&hit, 0).0;
        let indent: String = get(1).iter().collect();
        let lhs: String = get(7).iter().collect();
        output.push((
            cs(FAMILY),
            edit(
                source,
                &[(at, at, cs(&format!("{indent}{lhs} = {value};\n")))],
            ),
        ));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stage_negation_stack_store.variants" if args.len() == 3 => {
            let children = variants(&text(args[0]), &text(args[1]), &text(args[2]));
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

    const SOURCE: &str = "int f(View *camera, int input) {\n    int held[3];\n    int extent, angle, negative;\n    extent = input;\n    angle = camera->angle;\n    negative = -extent;\n    do { held[0] = extent; } while (0);\n    return rotate(angle) + negative + held[0];\n}\n";

    #[test]
    fn stages_the_stack_store_before_the_independent_load() {
        let children = variants(&cs(SOURCE), &cs("f"), &[]);
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("held[0] = extent;\n    angle = camera->angle;"));
        assert!(variants(&children[0].1, &cs("f"), &[]).is_empty());
    }

    #[test]
    fn handles_a_local_union_inside_a_single_pass_block() {
        let source = SOURCE
            .replace(
                "int held[3];",
                "union { float point[3]; int words[3]; } held;",
            )
            .replace("held[0]", "held.words[0]")
            .replace("    extent = input;", "    do {\n    extent = input;")
            .replace("    return rotate", "    } while (0);\n    return rotate");
        let children = variants(&cs(&source), &cs("f"), &[]);
        assert_eq!(children.len(), 1);
        let child: String = children[0].1.iter().collect();
        assert!(child.contains("held.words[0] = extent;\n    angle = camera->angle;"));
    }

    #[test]
    fn rejects_qualified_or_previously_accessed_storage_and_mismatched_values() {
        for source in [
            SOURCE.replace("int held[3]", "volatile int held[3]"),
            SOURCE.replace("extent = input;", "expose(held);\n    extent = input;"),
            SOURCE.replace("int held[3];", "{ int held[3]; }"),
            SOURCE.replace("extent = input;", "if (input)\n    extent = input;"),
            SOURCE.replace("negative = -extent;", "negative = -input;"),
            SOURCE.replace("angle = camera->angle;", "extent = camera->angle;"),
        ] {
            assert!(variants(&cs(&source), &cs("f"), &[]).is_empty(), "{source}");
        }
    }
}
