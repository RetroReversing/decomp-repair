//! Reuse a dead signed halfword for a narrowed vertex depth.
use std::collections::{BTreeMap, BTreeSet};

use super::c_scan::enclosing_block;
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::{arm_flow, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reuse_dead_vertex_halfword_for_depth";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 139,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

// Parenthesized declarations and comma declarators could hide the scalar.
// A sole parenthesized argument on the right of an assignment is a read.
fn ambiguous_binding(body: &[char], name: &str) -> bool {
    re(&format!(
        concat!(
            r"\(\s*\*+\s*(?:(?:const|volatile|restrict)\s+)*{name}\s*\)\s*(?=[;=(,\[])",
            r"|,\s*\**\s*{name}\s*(?=[;=)\[])",
            r"|(?:^|[;{{}}]|\bfor\s*\()\s*(?:{id}\s+)*{id}\s*\(\s*{name}\s*\)\s*(?=[;=,\[])",
        ),
        name = name,
        id = IDENT,
    ))
    .search(body, 0)
    .is_some()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "= -(s32) (u16) ") || !contains(source, "& 0xF800") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        super::csource::blank(header),
        cs("\n"),
        clean[..part.opening].to_vec(),
    ]
    .concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|u16|s32)\s*;")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
        || [
            ("s16", (16, true)),
            ("u16", (16, false)),
            ("s32", (32, true)),
        ]
        .into_iter()
        .any(|(ty, shape)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some(shape))
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let macros: Vec<_> = definitions
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 0))
        .collect();
    let control =
        re(r"\b(?:goto|break|continue|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if macros.iter().any(|body| control.search(body, 0).is_some()) {
        return vec![];
    }
    let macro_mentions = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        macros.iter().any(|body| token.search(body, 0).is_some())
    };

    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let negate = re_m(&format!(r"^[ \t]*({IDENT}) = -\(s32\) \(u16\) {IDENT}->z;"));
    let seed = re_m(&format!(
        r"^[ \t]*({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);"
    ));
    let labels = re(&format!(r"(?:^|[;{{}}\n])[ \t]*({IDENT})[ \t]*:(?!:)"));
    let gotos = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    let mut result = vec![];

    for hit in finditer(&negate, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let depth = group(clean, &hit, 1);
        if source[start..end] != clean[start..end]
            || macro_mentions(depth)
            || address_taken(part.body(), depth)
        {
            continue;
        }
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        let Some(switch_end) = close(clean, arm.2, '{', '}') else {
            continue;
        };
        if !switches(clean, part.opening, part.end).contains(&(arm.2, switch_end)) {
            continue;
        }
        let Some(ranges) = arms(clean, arm.2, switch_end) else {
            continue;
        };
        let Some(range) = ranges
            .iter()
            .find(|&&(from, to)| from <= start && start < to)
        else {
            continue;
        };

        let depth_name = spelling(depth);
        let depth_decl = re_m(&format!(r"^[ \t]*s32[ \t]+({depth_name})[ \t]*;"));
        let depth_decls = finditer(&depth_decl, clean, arm.0, start);
        let [depth_decl] = depth_decls.as_slice() else {
            continue;
        };
        let depth_decl_at = span(depth_decl, 1).0;
        let arm_text = &clean[arm.0..arm.1];
        let compound_depth_decl = re(&format!(r"\b{IDENT}\s+\(\s*(?:\*\s*)*{depth_name}\s*[)\[]"));
        if declarators(arm_text, depth) != [depth_decl_at - arm.0]
            || compound_depth_decl.search(arm_text, 0).is_some()
        {
            continue;
        }
        let Some(block_end) = enclosing_block(clean, depth_decl_at as isize, arm.0 as isize)
            .and_then(|at| usize::try_from(at).ok())
            .and_then(|at| close(clean, at, '{', '}'))
            .filter(|&block_end| end < block_end)
        else {
            continue;
        };
        let depth_token = re(&format!(r"\b{depth_name}\b"));
        let uses = finditer(&depth_token, clean, end, block_end);
        let [only_use] = uses.as_slice() else {
            continue;
        };
        let depth_use = span(only_use, 0);
        let direct = re_m(&format!(
            concat!(
                r"^[ \t]*({id})->z = \(s16\) \(({depth})\);\r?\n",
                r"[ \t]*\1\+\+;",
            ),
            id = IDENT,
            depth = depth_name
        ));
        let direct_uses = finditer(&direct, clean, end, block_end);
        let direct_use = direct_uses.iter().any(|m| span(m, 2) == depth_use);
        if !direct_use {
            let tail = re_m(&format!(
                concat!(
                    r"^[ \t]*({id})\(({id}), {id}, {id}, {id}, {id}, {id}, {id}, \(s16\) ({depth})\);\r?\n",
                    r"[ \t]*\2\+\+;",
                ),
                id = IDENT,
                depth = depth_name
            ));
            let calls = finditer(&tail, clean, end, block_end);
            let Some(call) = calls.iter().find(|m| span(m, 3) == depth_use) else {
                continue;
            };
            let helper = group(clean, call, 1);
            let signature = re_m(&format!(
                r"^[ \t]*static __inline__ void {}\({IDENT} \*{IDENT}, s16 {IDENT}, s16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u16 {IDENT}, u8 {IDENT}, s16 {IDENT}\) \{{",
                spelling(helper)
            ));
            if macro_mentions(helper) || signature.find_all(&context).len() != 1 {
                continue;
            }
        }
        let Some(depth_region) = initialized_region(clean, arm, span(&hit, 1).0, depth_use.0)
        else {
            continue;
        };
        let label_positions: BTreeMap<_, _> = finditer(&labels, clean, arm.0, arm.1)
            .iter()
            .map(|m| (spelling(group(clean, m, 1)), span(m, 1).0))
            .collect();
        if finditer(&gotos, clean, arm.0, arm.1).iter().any(|m| {
            label_positions
                .get(&spelling(group(clean, m, 1)))
                .is_none_or(|&to| to < span(m, 0).0)
        }) {
            continue;
        }

        for seed_hit in finditer(&seed, clean, arm.0, start) {
            let carrier = group(clean, &seed_hit, 1);
            let Some(decl) = locals.iter().find(|d| d.name(&part) == carrier) else {
                continue;
            };
            if decl.type_(&part) != cs("s16")
                || decl.end >= arm.0
                || depth_at(clean, part.opening + 1, decl.start) != 0
                || declarators(part.body(), carrier) != [decl.name_span.0 - part.opening - 1]
                || ambiguous_binding(part.body(), &spelling(carrier))
                || address_taken(part.body(), carrier)
                || macro_mentions(carrier)
            {
                continue;
            }
            let carrier_name = spelling(carrier);
            let pack = re_m(&format!(
                r"^[ \t]*s32 {IDENT} = \(\(s32\) \(({carrier_name}) << 0x10\) >> 8\);"
            ));
            let reads = finditer(&pack, clean, span(&seed_hit, 0).1, start);
            let [read] = reads.as_slice() else { continue };
            let token = re(&format!(r"\b{carrier_name}\b"));
            let write = span(&seed_hit, 1);
            let read = span(read, 1);
            let Some(shade_region) = initialized_region(clean, arm, write.0, read.0) else {
                continue;
            };
            let declaration = re(&format!(
                r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{carrier_name}\b[ \t]*(?=[,;=)\[])"
            ));
            if finditer(&token, clean, arm.0, arm.1)
                .iter()
                .map(|m| span(m, 0))
                .ne([write, read])
                || !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[shade_region, depth_region],
                )
                || !independent_arms(
                    &part,
                    &ranges,
                    carrier,
                    decl.name_span.0,
                    &token,
                    &declaration,
                )
            {
                continue;
            }

            let Some((flow, offset)) = arm_flow(&clean[range.0..range.1], carrier) else {
                continue;
            };
            if !flow.dead(carrier, offset + span(&hit, 1).0 - range.0) {
                continue;
            }

            // The earlier packed channel is dead, including on return to the
            // next face. The only later depth use already converts to s16.
            let (lhs, lhs_end) = span(&hit, 1);
            let rhs = lhs_end + " = ".len();
            result.push((
                cs(FAMILY),
                edit(
                    source,
                    &[
                        (lhs, lhs_end, carrier.to_vec()),
                        (rhs, rhs, cs("(s16) ")),
                        (depth_use.0, depth_use.1, carrier.to_vec()),
                    ],
                ),
            ));
            if result.len() == 8 {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_dead_vertex_halfword_for_depth.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str =
        "typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;";
    const SOURCE: &str = r#"static __inline__ void tail(Vertex *out, s16 s, s16 t, u16 r, u16 g, u16 b, u8 a, s16 z) {
out->z = z;
}
void f(void) {
s16 shade;
switch (mode) {
case 0:
{
shade = (u16) ((u32) (raw & 0xF800) >> 8);
{
s32 depth;
s32 packed = ((s32) (shade << 0x10) >> 8);
out->rg = (s16) (packed + g);
out++;
depth = -(s32) (u16) next->z;
tail(out, s, t, r, g, b, a, (s16) depth);
out++;
}
}
break;
case 1:
{
shade = 0;
observe(shade + 1);
}
break;
}
}"#;

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn shares_only_an_unescaped_depth_carrier_after_its_last_read() {
        let children = proposals(SOURCE);
        assert_eq!(children.len(), 1);
        let body = spelling(&children[0].1);
        assert!(body.contains("shade = (s16) -(s32) (u16) next->z;"));
        assert!(body.contains("tail(out, s, t, r, g, b, a, (s16) shade);"));
        for (from, to) in [
            ("s16 shade;", "volatile s16 shade;"),
            ("out->rg", "share(&shade);\nout->rg"),
            ("shade = 0;", "observe(shade + 1);\nshade = 0;"),
            ("shade = 0;", "goto resume;\nshade = 0;"),
            ("depth = -", "resume:\ndepth = -"),
            ("(s16) depth", "(s32) depth"),
            ("(s16) depth);", "(s16) depth);\nobserve(depth);"),
        ]
        .into_iter()
        {
            let mut source = SOURCE.replace(from, to);
            if from == "shade = 0;" && to.contains("goto") {
                source = source.replace("depth = -", "resume:\ndepth = -");
            } else if from == "depth = -" {
                source = source.replace("out++;\n}\n}", "out++;\ngoto resume;\n}\n}");
            }
            assert!(proposals(&source).is_empty(), "{from} => {to}");
        }
    }

    #[test]
    fn reuses_the_halfword_for_a_direct_depth_store_in_a_nested_block() {
        let source = SOURCE
            .replace("depth = -(s32)", "{\ndepth = -(s32)")
            .replace(
                "tail(out, s, t, r, g, b, a, (s16) depth);\nout++;",
                "out->s = s;\nout->z = (s16) (depth);\nout++;\n}",
            );
        let children = proposals(&source);
        assert_eq!(children.len(), 1);
        assert!(spelling(&children[0].1).contains("out->z = (s16) (shade);"));
        assert!(proposals(&source.replace("out++;\n}", "out++;\nobserve(depth);\n}")).is_empty());
    }
}
