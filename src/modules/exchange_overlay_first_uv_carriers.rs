//! Exchange two initialized halfwords for the first UV pair in an overlay.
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
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, ([01])\) \* 0x10;"
    ));
    let store = re_m(&format!(
        concat!(
            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({i}) \+ 8\) = ({i});\r?\n",
            r"[ \t]*\1->t = ({i});"
        ),
        i = IDENT,
    ));
    let mut proposals = Vec::new();
    for opening in finditer(&gate, clean, part.opening, part.end) {
        let from = span(&opening, 1).0;
        let Some((arm, end)) = arm_at(&scopes, from).zip(close(clean, from, '{', '}')) else {
            continue;
        };
        let loads = finditer(&load, clean, from, end);
        let [first, second] = loads.as_slice() else {
            continue;
        };
        let (s, t) = if group(clean, first, 3) == ['0'] {
            (first, second)
        } else {
            (second, first)
        };
        let s_name = group(clean, s, 1);
        let t_name = group(clean, t, 1);
        let buffer = group(clean, s, 2);
        if s_name == t_name
            || buffer != group(clean, t, 2)
            || group(clean, t, 3) != ['1']
            || group(clean, s, 3) != ['0']
        {
            continue;
        }
        let Some((s_decl, t_outer)) = locals
            .iter()
            .find(|d| d.name(&part) == s_name)
            .zip(locals.iter().find(|d| d.name(&part) == t_name))
        else {
            continue;
        };
        let s_local =
            enclosing_block(clean, s_decl.start as isize, arm.0 as isize) == Some(from as isize);
        let s_outer = depth_at(clean, part.opening + 1, s_decl.start) == 0 && s_decl.end < arm.2;
        if s_decl.type_(&part) != cs("s16")
            || t_outer.type_(&part) != cs("s16")
            || (!s_local && !s_outer)
            || depth_at(clean, part.opening + 1, t_outer.start) != 0
            || t_outer.end >= arm.2
            || s_decl.end >= span(s, 0).0
        {
            continue;
        }
        let pairs = finditer(&store, clean, span(second, 0).1, end);
        let Some(pair) = pairs
            .iter()
            .find(|m| group(clean, m, 2) == s_name && group(clean, m, 3) == t_name)
        else {
            continue;
        };
        let cursor = group(clean, pair, 1);
        if !cursors.contains(&spelling(cursor)) {
            continue;
        }
        let s_word = re(&format!(r"\b{}\b", spelling(s_name)));
        let t_word = re(&format!(r"\b{}\b", spelling(t_name)));
        let blocked = [s_name, t_name, buffer, cursor].into_iter().any(|name| {
            let token = re(&format!(r"\b{}\b", spelling(name)));
            definitions
                .iter()
                .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
        });
        let s_refs = [span(s, 1), span(pair, 2)];
        let t_refs = [span(t, 1), span(pair, 3)];
        let declarations = |name: &[char]| {
            let spelling = spelling(name);
            re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
            ))
        };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
        else {
            continue;
        };
        let Some((s_run, t_run)) = initialized_region(clean, arm, s_refs[0].0, s_refs[1].0)
            .zip(initialized_region(clean, arm, t_refs[0].0, t_refs[1].0))
        else {
            continue;
        };
        if blocked
            || s_run.1 != end
            || t_run.1 != end
            || (s_local && s_word.find_all(part.body()).len() != 3)
            || (s_local
                && finditer(&t_word, clean, arm.0, arm.1)
                    .iter()
                    .map(|m| span(m, 0))
                    .ne(t_refs))
            || (s_outer
                && finditer(&s_word, clean, from, end)
                    .iter()
                    .map(|m| span(m, 0))
                    .ne(s_refs))
            || (s_outer
                && finditer(&t_word, clean, from, end)
                    .iter()
                    .map(|m| span(m, 0))
                    .ne(t_refs))
            || !jumps_stay_in_arm(
                clean,
                part.opening,
                part.end,
                &scopes,
                &BTreeSet::new(),
                arm,
                &[s_run, t_run],
            )
            || !independent_arms(
                &part,
                &ranges,
                t_name,
                t_outer.name_span.0,
                &t_word,
                &declarations(t_name),
            )
        {
            continue;
        }
        if s_outer {
            if !independent_arms(
                &part,
                &ranges,
                s_name,
                s_decl.name_span.0,
                &s_word,
                &declarations(s_name),
            ) || [s_name, t_name].into_iter().any(|name| {
                !arm_flow(&clean[arm.0..arm.1], name).is_some_and(|(flow, offset)| {
                    confines_live_range(&flow, name, offset + from - arm.0, offset + end - arm.0)
                })
            }) {
                continue;
            }
        }
        let changes: Vec<_> = s_refs
            .into_iter()
            .map(|(a, b)| (a, b, t_name.to_vec()))
            .chain(t_refs.into_iter().map(|(a, b)| (a, b, s_name.to_vec())))
            .collect();
        proposals.push((
            cs(if s_outer { SHARED } else { FAMILY }),
            edit(source, &changes),
        ));
        if proposals.len() == 6 {
            return proposals;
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
