//! Exchange initialized texture halfwords within an overlay draw.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, view, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "exchange_overlay_first_uv_carriers";
const SHARED: &str = "exchange_overlay_shared_uv_carriers";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, SHARED],
    needs: &["source", "name", "header"],
    order: 111,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(token: &[char]) -> String {
    token.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 0) * 0x10") || !contains(source, "*(s16 *)((u8 *)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let prelude = super::csource::blank(header);
    let context = [&prelude, &cs("\n"), &clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u8)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u8", 8, false)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let field = re_m(r"^[ \t]*#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
    let [definition] = fields.as_slice() else {
        return vec![];
    };
    if group(&context, definition, 0)
        != cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))")
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let definitions = macros.find_all(&context);
    let control = re(r"\b(?:goto|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if definitions
        .iter()
        .any(|hit| control.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let cursors = texture_cursors(source, clean, &prelude, part.opening, part.end);
    let locals = locals_for(&part);
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([013])\) \* 0x10;"
    ));
    let store = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({i}) \+ 8\) = ({i});\r?\n",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let consecutive_t = re_m(&format!(
        concat!(
            r"^[ \t]*({i})->t = ({i});\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1\+\+;\r?\n",
            r"(?:(?![ \t]*\1(?:\+\+;|->t = ))[^\r\n]+\r?\n){{0,16}}",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let mut regions = BTreeSet::new();
    for opening in finditer(&gate, clean, part.opening, part.end) {
        let from = span(&opening, 1).0;
        if let Some((arm, end)) = arm_at(&scopes, from).zip(close(clean, from, '{', '}')) {
            regions.insert((false, from, end, arm));
        }
    }
    // Base draws also stage consecutive T coordinates in a single submission block.
    for capture in finditer(&load, clean, part.opening, part.end) {
        let at = span(&capture, 0).0;
        if group(clean, &capture, 3) != cs("1") {
            continue;
        }
        let Some(arm) = arm_at(&scopes, at) else {
            continue;
        };
        let Some(from) = enclosing_block(clean, at as isize, arm.0 as isize) else {
            continue;
        };
        let from = from as usize;
        if let Some(end) = close(clean, from, '{', '}') {
            if !regions.contains(&(false, from, end, arm)) {
                regions.insert((true, from, end, arm));
            }
        }
    }
    let mut proposals = Vec::new();
    for (base_draw, from, end, arm) in regions {
        let loads = finditer(&load, clean, from, end);
        let at = |byte| {
            let mut matches = loads.iter().filter(|hit| group(clean, hit, 3) == [byte]);
            let first = matches.next()?;
            matches.next().is_none().then_some(first)
        };
        for (first_byte, second_byte, output) in [('0', '1', &store), ('1', '3', &consecutive_t)] {
            if base_draw && first_byte != '1' {
                continue;
            }
            let Some((first, second)) = at(first_byte).zip(at(second_byte)) else {
                continue;
            };
            let first_name = group(clean, first, 1);
            let second_name = group(clean, second, 1);
            let buffer = group(clean, first, 2);
            if first_name == second_name || buffer != group(clean, second, 2) {
                continue;
            }
            let Some((first_decl, second_decl)) = locals
                .iter()
                .find(|d| d.name(&part) == first_name)
                .zip(locals.iter().find(|d| d.name(&part) == second_name))
            else {
                continue;
            };
            let first_local = enclosing_block(clean, first_decl.start as isize, arm.0 as isize)
                == Some(from as isize);
            let first_shared =
                depth_at(clean, part.opening + 1, first_decl.start) == 0 && first_decl.end < arm.2;
            if first_decl.type_(&part) != cs("s16")
                || second_decl.type_(&part) != cs("s16")
                || (!first_local && !first_shared)
                || (first_byte == '1' && !first_shared)
                || depth_at(clean, part.opening + 1, second_decl.start) != 0
                || second_decl.end >= arm.2
                || first_decl.end >= span(first, 0).0
            {
                continue;
            }
            let after_loads = span(first, 0).1.max(span(second, 0).1);
            let pairs = finditer(output, clean, after_loads, end);
            let Some(pair) = pairs
                .iter()
                .find(|m| group(clean, m, 2) == first_name && group(clean, m, 3) == second_name)
            else {
                continue;
            };
            let cursor = group(clean, pair, 1);
            if !cursors.contains(&spelling(cursor)) {
                continue;
            }
            let first_word = re(&format!(r"\b{}\b", spelling(first_name)));
            let second_word = re(&format!(r"\b{}\b", spelling(second_name)));
            let blocked = [first_name, second_name, buffer, cursor]
                .into_iter()
                .any(|name| {
                    let token = re(&format!(r"\b{}\b", spelling(name)));
                    definitions
                        .iter()
                        .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
                });
            let first_refs = [span(first, 1), span(pair, 2)];
            let second_refs = [span(second, 1), span(pair, 3)];
            let declarations = |name: &[char]| {
                let spelling = spelling(name);
                re(&format!(
                    r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
                ))
            };
            let Some(ranges) =
                close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
            else {
                continue;
            };
            let Some((first_run, second_run)) =
                initialized_region(clean, arm, first_refs[0].0, first_refs[1].0).zip(
                    initialized_region(clean, arm, second_refs[0].0, second_refs[1].0),
                )
            else {
                continue;
            };
            if blocked
                || first_run.1 != end
                || second_run.1 != end
                || (first_local && first_word.find_all(part.body()).len() != 3)
                || (first_local
                    && finditer(&second_word, clean, arm.0, arm.1)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(second_refs))
                || (base_draw
                    && [&first_word, &second_word]
                        .into_iter()
                        .zip([first_refs, second_refs])
                        .any(|(word, refs)| {
                            finditer(word, clean, arm.0, arm.1)
                                .iter()
                                .map(|m| span(m, 0))
                                .ne(refs)
                        }))
                || (first_shared
                    && finditer(&first_word, clean, from, end)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(first_refs))
                || (first_shared
                    && finditer(&second_word, clean, from, end)
                        .iter()
                        .map(|m| span(m, 0))
                        .ne(second_refs))
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[first_run, second_run],
                )
                || !independent_arms(
                    &part,
                    &ranges,
                    second_name,
                    second_decl.name_span.0,
                    &second_word,
                    &declarations(second_name),
                )
            {
                continue;
            }
            if first_shared {
                if !independent_arms(
                    &part,
                    &ranges,
                    first_name,
                    first_decl.name_span.0,
                    &first_word,
                    &declarations(first_name),
                ) || [first_name, second_name].into_iter().any(|name| {
                    !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                        confines_live_range(
                            &flow,
                            name,
                            offset + from - arm.0,
                            offset + end - arm.0,
                        )
                    })
                }) {
                    continue;
                }
            }
            let changes: Vec<_> = first_refs
                .into_iter()
                .map(|(a, b)| (a, b, second_name.to_vec()))
                .chain(
                    second_refs
                        .into_iter()
                        .map(|(a, b)| (a, b, first_name.to_vec())),
                )
                .collect();
            proposals.push((
                cs(if first_shared { SHARED } else { FAMILY }),
                edit(source, &changes),
            ));
            if proposals.len() == 6 {
                return proposals;
            }
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, name, header] = args else {
        return None;
    };
    if method != "exchange_overlay_first_uv_carriers.variants" {
        return None;
    }
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = r#"typedef signed char s8;
typedef unsigned char u8;
typedef short s16;
typedef unsigned short u16;
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
"#;
    const SAMPLE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void draw(void) {
s16 t_coord;
switch (mode) {
case 0:
{
if (flags != 0x60) {
s16 s;
t_coord = M2C_FIELD(texture, u8 *, 1) * 0x10;
s = M2C_FIELD(texture, u8 *, 0) * 0x10;
out->z = 0;
*(s16 *)((u8 *)out + 8) = s;
out->t = t_coord;
out++;
}
}
break;
case 1:
{
t_coord = 16;
observe(t_coord);
}
break;
}
}
"#;

    #[test]
    fn exchanges_the_two_initialized_texture_carriers() {
        let expected = SAMPLE
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "s = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "s = M2C_FIELD(texture, u8 *, 0)",
                "t_coord = M2C_FIELD(texture, u8 *, 0)",
            )
            .replace("+ 8) = s;", "+ 8) = t_coord;")
            .replace("out->t = t_coord;", "out->t = s;");
        assert_eq!(
            variants(&cs(SAMPLE), &cs("draw"), &cs(HEADER)),
            [(cs(FAMILY), cs(&expected))]
        );
    }

    #[test]
    fn exchanges_function_locals_only_within_the_overlay() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 s;")
            .replace(
                "if (flags != 0x60) {\ns16 s;",
                "s = 0;\nobserve(s);\nif (flags != 0x60) {",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "s = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "s = M2C_FIELD(texture, u8 *, 0)",
                "t_coord = M2C_FIELD(texture, u8 *, 0)",
            )
            .replace("+ 8) = s;", "+ 8) = t_coord;")
            .replace("out->t = t_coord;", "out->t = s;");
        assert_eq!(
            variants(&cs(&source), &cs("draw"), &cs(HEADER)),
            [(cs(SHARED), cs(&expected))]
        );

        for live_out in ["s", "t_coord"] {
            let later_read = source.replace(
                "out++;\n}\n}\nbreak;",
                &format!("out++;\n}}\nobserve({live_out});\n}}\nbreak;"),
            );
            assert!(variants(&cs(&later_read), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }

    #[test]
    fn exchanges_t_across_consecutive_vertices() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 next_t;")
            .replace(
                "s = M2C_FIELD",
                "next_t = M2C_FIELD(texture, u8 *, 3) * 0x10;\ns = M2C_FIELD",
            )
            .replace(
                "out->t = t_coord;\nout++;",
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;\nout++;",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "next_t = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "next_t = M2C_FIELD(texture, u8 *, 3)",
                "t_coord = M2C_FIELD(texture, u8 *, 3)",
            )
            .replace(
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;",
                "out->t = next_t;\nout++;\nout->z = 0;\nout->t = t_coord;",
            );
        let proposals = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(proposals.contains(&(cs(SHARED), cs(&expected))));
        let separated = source.replace("out++;\nout->z = 0;", "out++;\n    out++;\nout->z = 0;");
        assert!(variants(&cs(&separated), &cs("draw"), &cs(HEADER))
            .iter()
            .all(|(family, _)| *family != cs(SHARED)));
    }

    #[test]
    fn exchanges_consecutive_t_carriers_in_a_base_draw_block() {
        let source = SAMPLE
            .replace("s16 t_coord;", "s16 t_coord;\ns16 next_t;")
            .replace("flags != 0x60", "face_visible")
            .replace(
                "out->t = t_coord;\nout++;",
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;\nout++;",
            )
            .replace(
                "s = M2C_FIELD",
                "next_t = M2C_FIELD(texture, u8 *, 3) * 0x10;\ns = M2C_FIELD",
            );
        let expected = source
            .replace(
                "t_coord = M2C_FIELD(texture, u8 *, 1)",
                "next_t = M2C_FIELD(texture, u8 *, 1)",
            )
            .replace(
                "next_t = M2C_FIELD(texture, u8 *, 3)",
                "t_coord = M2C_FIELD(texture, u8 *, 3)",
            )
            .replace(
                "out->t = t_coord;\nout++;\nout->z = 0;\nout->t = next_t;",
                "out->t = next_t;\nout++;\nout->z = 0;\nout->t = t_coord;",
            );
        assert_eq!(
            variants(&cs(&source), &cs("draw"), &cs(HEADER)),
            [(cs(SHARED), cs(&expected))]
        );
        for (original, replacement) in [
            ("out->z = 0;", "observe(&t_coord);\nout->z = 0;"),
            (
                "out++;\n}\n}\nbreak;",
                "out++;\n}\nobserve(next_t);\n}\nbreak;",
            ),
            ("out++;\nout->z = 0;", "out++;\nout++;\nout->z = 0;"),
        ] {
            assert!(variants(
                &cs(&source.replace(original, replacement)),
                &cs("draw"),
                &cs(HEADER)
            )
            .is_empty());
        }
    }

    #[test]
    fn only_swaps_a_complete_unescaped_pair() {
        for source in [
            SAMPLE.replace("t_coord = 16;", "observe(t_coord);\nt_coord = 16;"),
            SAMPLE.replace("out->z = 0;", "observe(s);"),
            SAMPLE.replace("out->z = 0;", "observe(&t_coord);"),
            SAMPLE
                .replace("out->z = 0;", "out->z = 0;\nready:")
                .replace("s16 s;", "s16 s;\ngoto ready;"),
            SAMPLE.replace("s16 s;", "volatile s16 s;"),
            SAMPLE.replace("texture, u8 *, 0", "otherTexture, u8 *, 0"),
            SAMPLE.replace("u8 *, 0", "u8 *, 1"),
        ] {
            assert!(variants(&cs(&source), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
