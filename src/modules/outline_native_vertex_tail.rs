//! Pass a native vertex's texture, color and depth scalars through an inline tail writer.
use super::c_scan::enclosing_block;
use super::capture_next_vertex_input::local_depth;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "outline_native_vertex_tail";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 126,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spell(value: &[char]) -> String {
    value.iter().collect()
}

fn visible(part: &View, decl: &Decl, before: usize) -> bool {
    if decl.end > before {
        return false;
    }
    let Some(block) = enclosing_block(&part.clean, decl.start as isize, part.opening as isize)
    else {
        return false;
    };
    block >= 0 && close(&part.clean, block as usize, '{', '}').is_some_and(|end| before < end)
}

fn tail_helper(ty: &str, name: &str) -> String {
    format!(
        concat!(
            "static __inline__ void {name}({ty} *out, s16 s, s16 t, ",
            "u16 red, u16 green, u16 blue, u8 alpha, s16 z) {{\n",
            "    out->s = s;\n",
            "    out->t = t;\n",
            "    out->rg = (s16) (((s32)((u32)red << 16) >> 8) + green);\n",
            "    out->ba = (s16) (((s32)((u32)blue << 16) >> 8) + alpha);\n",
            "    out->z = z;\n",
            "}}\n",
        ),
        name = name,
        ty = ty,
    )
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->ba = (s16)") || !contains(source, " = -(s32) (u16)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((function_start, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let clean_header = super::csource::blank(header);
    let context = [&clean_header[..], &['\n'], &part.clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32|u32|u8)\s*;")
            .search(&context, 0)
            .is_some()
        || [
            ("s16", 16, true),
            ("u16", 16, false),
            ("s32", 32, true),
            ("u32", 32, false),
            ("u8", 8, false),
        ]
        .into_iter()
        .any(|(ty, bits, signed)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
        })
    {
        return vec![];
    }
    let macro_pattern = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_pattern
        .find_all(&context)
        .iter()
        .map(|hit| spell(group(&context, hit, 1)))
        .collect();
    if [
        "static",
        "__inline__",
        "void",
        "s16",
        "u16",
        "s32",
        "u32",
        "u8",
        "out",
        "s",
        "t",
        "rg",
        "ba",
        "z",
        "red",
        "green",
        "blue",
        "alpha",
    ]
    .iter()
    .any(|reserved| macros.contains(*reserved))
    {
        return vec![];
    }

    let locals = locals_for(&part);
    let helper_name = spell(&fresh(source, &context, &cs("writeNativeQuadVertexTail")));
    let mut proposals = Vec::new();
    for cursor in texture_cursors(source, &part.clean, header, part.opening, part.end) {
        let pointer = re_m(&format!(
            r"^[ \t]*extern[ \t]+({IDENT})[ \t]*\*[ \t]*{cursor};"
        ));
        let cursor_types: BTreeSet<_> = pointer
            .find_all(&context)
            .iter()
            .map(|hit| spell(group(&context, hit, 1)))
            .collect();
        if cursor_types.len() != 1 || macros.contains(&cursor) {
            continue;
        }
        let kind = cursor_types.first().unwrap();
        if macros.contains(kind)
            || re(&format!(r"\bvolatile\b[^;{{}}\r\n]*\b{cursor}\b"))
                .search(&context, 0)
                .is_some()
        {
            continue;
        }
        let pattern = re_m(&format!(
            concat!(
                r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
                r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
                r"[ \t]*({id}) = -\(s32\) \(u16\) \1->z;\r?\n",
                r"(([ \t]*){cursor}->s = (?:\(s16\) )?({id});\r?\n",
                r"[ \t]*{cursor}->t = (?:\(s16\) )?({id});\r?\n",
                r"[ \t]*\{{\r?\n",
                r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
                r"[ \t]*{cursor}->rg = \(s16\) \(\7 \+ ({id})\);\r?\n[ \t]*\}}\r?\n",
                r"[ \t]*\{{\r?\n",
                r"[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
                r"[ \t]*{cursor}->ba = \(s16\) \(\10 \+ ({id})\);\r?\n[ \t]*\}}\r?\n",
                r"[ \t]*{cursor}->z = \(s16\) \(\2\);\r?\n)",
                r"[ \t]*{cursor}\+\+;\r?\n",
            ),
            cursor = cursor,
            id = IDENT,
        ));
        for matched in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
            let (start, end) = span(&matched, 0);
            if source[start..end] != part.clean[start..end] {
                continue;
            }
            let (tail_start, tail_end) = span(&matched, 3);
            // Arguments are ordinary values whose reads cannot alias any vertex field.
            let arguments = [
                (5, &["s16", "u16"][..]),
                (6, &["s16", "u16"][..]),
                (8, &["u16"][..]),
                (9, &["u16"][..]),
                (11, &["u16"][..]),
                (12, &["u8"][..]),
            ];
            let values: Vec<_> = arguments
                .iter()
                .map(|(index, _)| group(&part.clean, &matched, *index))
                .collect();
            let depth = group(&part.clean, &matched, 2);
            if macros.contains(&spell(depth))
                || !local_depth(&part, start, depth)
                || values.iter().zip(arguments).any(|(value, (_, types))| {
                    macros.contains(&spell(value))
                        || !locals.iter().any(|decl| {
                            decl.name(&part) == *value
                                && types.iter().any(|ty| decl.type_(&part) == cs(ty))
                                && visible(&part, decl, tail_start)
                        })
                })
            {
                continue;
            }
            let indent = spell(group(&part.clean, &matched, 4));
            let mut actuals: Vec<_> = values.into_iter().map(spell).collect();
            actuals.push(format!("(s16) {}", spell(depth)));
            let newline = if source[tail_end - 2] == '\r' {
                "\r\n"
            } else {
                "\n"
            };
            let insert = tail_helper(kind, &helper_name).replace('\n', newline);
            let call = format!(
                "{indent}{helper_name}({cursor}, {});{newline}",
                actuals.join(", ")
            );
            let edits = [
                (function_start, function_start, cs(&insert)),
                (tail_start, tail_end, cs(&call)),
            ];
            proposals.push((cs(FAMILY), edit(source, &edits)));
            if proposals.len() >= 8 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "outline_native_vertex_tail.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = concat!(
        "typedef signed short s16;\ntypedef unsigned short u16;\n",
        "typedef signed int s32;\ntypedef unsigned int u32;\ntypedef unsigned char u8;\n",
        "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;\n",
        "extern Vertex *cursor;\nextern Vertex *screen;\n",
    );
    const SOURCE: &str = concat!(
        "void draw(void) {\ns16 u;\ns16 v;\nu16 r;\nu16 g;\nu16 b;\nu8 opacity;\ns32 depth;\n",
        "u = 1;\nv = 2;\nr = 3;\ng = 4;\nb = 5;\nopacity = 6;\n",
        "*(s16 *)cursor = (u16) (u16) screen->x;\n",
        "cursor->y = (s16) -(s16) (u16) screen->y;\n",
        "depth = -(s32) (u16) screen->z;\n",
        "cursor->s = (s16) u;\ncursor->t = v;\n",
        "{\ns32 high = ((s32) (r << 0x10) >> 8);\ncursor->rg = (s16) (high + g);\n}\n",
        "{\ns32 high = ((s32) (b << 0x10) >> 8);\ncursor->ba = (s16) (high + opacity);\n}\n",
        "cursor->z = (s16) (depth);\ncursor++;\n}\n",
    );

    #[test]
    fn keeps_the_coordinate_reads_and_cursor_publication() {
        let children = variants(&cs(SOURCE), &cs("draw"), &cs(HEADER));
        assert_eq!(children.len(), 1);
        let candidate = spell(&children[0].1);
        assert!(
            candidate.starts_with("static __inline__ void writeNativeQuadVertexTail(Vertex *out,")
        );
        assert!(candidate.contains(concat!(
            "depth = -(s32) (u16) screen->z;\n",
            "writeNativeQuadVertexTail(cursor, u, v, r, g, b, opacity, (s16) depth);\n",
            "cursor++;",
        )));
        assert!(candidate.contains("out->s = s;\n    out->t = t;"));
    }

    #[test]
    fn accepts_unsigned_texture_and_a_depth_name_reused_in_another_block() {
        let fixture = SOURCE
            .replace("s16 v;", "u16 v;")
            .replace("s32 depth;", "{\ns32 depth;\n}\n{\ns32 depth;")
            .replace("cursor++;\n}", "cursor++;\n}\n}");
        assert_eq!(variants(&cs(&fixture), &cs("draw"), &cs(HEADER)).len(), 1);
    }

    #[test]
    fn declines_observable_or_unproven_arguments() {
        for changed in [
            SOURCE.replace("u8 opacity;", "volatile u8 opacity;"),
            SOURCE.replace("u16 g;", "u16 g;\nconsume(&g);"),
            SOURCE.replace("u16 r;", "s32 r;"),
            SOURCE.replace("u16 r;", "{\nu16 r;\n}\n"),
            SOURCE.replace("cursor->t = v;", "cursor->t = v;\nobserve();"),
            SOURCE.replace(
                "cursor->z = (s16) (depth);",
                "cursor->z = (s16) (depth); /* keep */",
            ),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &cs(HEADER)).is_empty());
        }
        let macro_header = format!("{HEADER}\n#define red bad\n");
        assert!(variants(&cs(SOURCE), &cs("draw"), &cs(&macro_header)).is_empty());
    }
}
