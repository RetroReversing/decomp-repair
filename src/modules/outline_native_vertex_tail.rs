//! Pass a native vertex's texture, color and depth scalars through an inline tail writer.
use super::c_scan::enclosing_block;
use super::capture_next_vertex_input::local_depth;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, locals_for, macro_argument_mentions, refs, view, Decl, View, IDENT,
};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::reuse_native_triangle_red_halfword::unbraced_arms;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "outline_native_vertex_tail";
const REUSE_DEPTH: &str = "reuse_native_vertex_tail_depth_carrier";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, REUSE_DEPTH],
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

fn reuse_tail_depth(
    part: &View,
    context: &[char],
    macros: &BTreeSet<String>,
    locals: &[Decl],
    cursor: &str,
    kind: &str,
) -> Vec<(Text, Text)> {
    let (start, stop) = (part.opening, part.end);
    let clean = &part.clean;
    let helper = re_m(&format!(r"^static __inline__ void ({IDENT})\("));
    let helpers = finditer(&helper, clean, 0, start);
    if helpers.is_empty() {
        return vec![];
    }
    let Some(mut arms) = switch_arms(clean, start, stop) else { return vec![] };
    arms.extend(unbraced_arms(clean, start, stop));
    let macro_text = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = finditer(&macro_text, context, 0, context.len());
    let macro_mentions = |word: &crate::pyre::Regex| {
        definitions.iter().any(|hit| word.search(group(context, hit, 0), 0).is_some())
    };
    let mut proposals = Vec::new();
    for candidate in helpers {
        let helper_name = spell(group(clean, &candidate, 1));
        let helper_start = span(&candidate, 0).0;
        let newline = if contains(&clean[helper_start..start], "\r\n") { "\r\n" } else { "\n" };
        let definition = cs(&tail_helper(kind, &helper_name).replace('\n', newline));
        if !part.source[helper_start..start].starts_with(&definition) || macros.contains(&helper_name) {
            continue;
        }
        let tail = re_m(&format!(concat!(
            r"^[ \t]*\*\(s16 \*\){cursor} = \(u16\) \(u16\) ({id})->x;\r?\n",
            r"[ \t]*{cursor}->y = \(s16\) -\(s16\) \(u16\) \1->y;\r?\n",
            r"[ \t]*({id}) = \(s16\) -\(s32\) \(u16\) \1->z;\r?\n",
            r"[ \t]*{helper_name}\({cursor}(?:, {id}){{6}}, \(s16\) (\2)\);\r?\n",
            r"[ \t]*{cursor}\+\+;\r?\n"
        ), id = IDENT, cursor = cursor, helper_name = helper_name));
        for hit in finditer(&tail, clean, start + 1, stop) {
            let (lo, hi) = span(&hit, 0);
            let replaced = [span(&hit, 2), span(&hit, 3)];
            let old = group(clean, &hit, 2);
            let old_name = spell(old);
            let word = re(&format!(r"\b{old_name}\b"));
            let old_bindings: Vec<_> = locals.iter().filter(|decl| decl.name(part) == old).collect();
            let [old_decl] = old_bindings.as_slice() else { continue };
            let Some(arm) = arm_at(&arms, lo) else { continue };
            let block = enclosing_block(clean, lo as isize, start as isize).unwrap_or(-1);
            let Ok(block) = usize::try_from(block) else { continue };
            let Some(end) = close(clean, block, '{', '}') else { continue };
            if part.source[lo..hi] != clean[lo..hi] || hi >= end || !clean[hi..end - 1].iter().all(|c| c.is_whitespace())
                || old_decl.type_(part) != cs("s16") || !visible(part, old_decl, lo)
                || macros.contains(&old_name) || address_taken(part.body(), old)
                || macro_mentions(&word) || macro_argument_mentions(context, part.body(), &word)
                || word.search(&clean[hi..arm.1], 0).is_some()
            {
                continue;
            }

            // Every remaining use of the old halfword needs a fresh write
            // on its own path. This also proves the next loop iteration
            // cannot read the removed staging assignment.
            let write = re_m(&format!(r"^[ \t]*({old_name}) = ([^;={{}}\r\n]+);\r?$"));
            let writes: BTreeSet<_> = finditer(&write, clean, start + 1, stop).iter()
                .filter(|hit| word.search(group(clean, hit, 2), 0).is_none())
                .map(|hit| span(hit, 1).0).collect();
            let mut live = Vec::new();
            let mut used = BTreeSet::new();
            if !refs(part, old_decl).into_iter().filter(|r| !replaced.contains(r)).all(|(at, _)| {
                let Some(owner) = arm_at(&arms, at).filter(|owner| owner.2 == arm.2) else { return false };
                if live.iter().any(|&(lo, hi)| lo <= at && at < hi) {
                    return true;
                }
                if !writes.contains(&at) {
                    return false;
                }
                let Some(expiry) = initialized_region(clean, owner, at, at) else { return false };
                live.push(expiry);
                used.insert(owner);
                true
            }) {
                continue;
            }
            live.push((replaced[0].0, hi));
            if !jumps_stay_in_arm(clean, start, stop, &arms, &used, arm, &live) {
                continue;
            }

            let candidates = re_m(&format!(r"^[ \t]*s32[ \t]+({IDENT});\r?$"));
            for decl in finditer(&candidates, clean, block + 1, lo) {
                let (decl_start, decl_end) = span(&decl, 0);
                if enclosing_block(clean, decl_start as isize, start as isize) != Some(block as isize) {
                    continue;
                }
                let carrier = group(clean, &decl, 1);
                let name = spell(carrier);
                let word = re(&format!(r"\b{name}\b"));
                if macros.contains(&name) || address_taken(&clean[block..end], carrier)
                    || macro_mentions(&word) || macro_argument_mentions(context, &clean[block..end], &word)
                {
                    continue;
                }
                let uses: Vec<_> = finditer(&word, clean, decl_end, end).iter()
                    .map(|hit| span(hit, 0)).collect();
                let staged = re_m(&format!(r"^[ \t]*({name}) = -\(s32\) \(u16\) {IDENT}->z;\r?$"));
                let publish = re_m(&format!(r"^[ \t]*{cursor}->z = \(s16\) \(({name})\);\r?$"));
                let writes = finditer(&staged, clean, decl_end, lo);
                let reads = finditer(&publish, clean, decl_end, lo);
                if let ([first, second], [first_read, second_read]) = (&writes[..], &reads[..]) {
                    if uses != [span(first, 1), span(first_read, 1), span(second, 1), span(second_read, 1)] {
                        continue;
                    }
                    let edits = replaced.map(|(lo, hi)| (lo, hi, carrier.to_vec()));
                    proposals.push((cs(REUSE_DEPTH), edit(&part.source, &edits)));
                }
            }
        }
    }
    proposals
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
    let mut reuse = Vec::new();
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
        reuse.extend(reuse_tail_depth(&part, &context, &macros, &locals, &cursor, kind));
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
                proposals.extend(reuse);
                return proposals;
            }
        }
    }
    proposals.extend(reuse);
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

    fn reuse_fixture() -> String {
        tail_helper("Vertex", "writeTail") + concat!(
            "void draw(s32 kind) {\ns16 previous;\n",
            "s16 u;\ns16 v;\nu16 r;\nu16 g;\nu16 b;\nu8 opacity;\n",
            "u = 1;\nv = 2;\nr = 3;\ng = 4;\nb = 5;\nopacity = 6;\n",
            "switch (kind) {\ncase 1:\n{\n",
            "s32 depth;\n",
            "depth = -(s32) (u16) screen->z;\ncursor->z = (s16) (depth);\ncursor++;\n",
            "{\ndepth = -(s32) (u16) screen->z;\ncursor->z = (s16) (depth);\ncursor++;\n}\n",
            "*(s16 *)cursor = (u16) (u16) screen->x;\n",
            "cursor->y = (s16) -(s16) (u16) screen->y;\n",
            "previous = (s16) -(s32) (u16) screen->z;\n",
            "writeTail(cursor, u, v, r, g, b, opacity, (s16) previous);\n",
            "cursor++;\n}\nbreak;\ncase 2:\n{\ns32 depth;\n",
            "depth = 1;\nprevious = 2;\nconsume(previous);\nconsume(depth);\n}\nbreak;\n}\n}\n",
        )
    }

    #[test]
    fn reuses_a_consumed_depth_carrier_at_the_inline_tail() {
        let input = reuse_fixture();
        let children = |code: &str, header: &str| {
            variants(&cs(code), &cs("draw"), &cs(header)).into_iter()
                .filter(|(family, _)| *family == cs(REUSE_DEPTH)).collect::<Vec<_>>()
        };
        let expected = input.replace("previous = (s16) -(s32)", "depth = (s16) -(s32)")
            .replace("(s16) previous);", "(s16) depth);");
        assert_eq!(children(&input, HEADER), [(cs(REUSE_DEPTH), cs(&expected))]);
        for invalid in [
            input.replace("previous = 2;\n", ""),
            input.replace("writeTail(cursor,", "consume(depth);\nwriteTail(cursor,"),
            input.replace("out->z = z;", "out->z = (s16)(z + 1);"),
            input.replace("previous = 2;", "escape(&previous);\nprevious = 2;"),
        ] {
            assert!(children(&invalid, HEADER).is_empty(), "{invalid}");
        }
        let hidden = format!("{HEADER}\n#define previousDepth depth\n");
        assert!(children(&input, &hidden).is_empty());
    }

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
