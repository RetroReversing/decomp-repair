//! Exchange the locals that hold one packed native vertex's S and T coordinates.
use super::c_scan::enclosing_block;
use super::case_temporary_repairs::switches;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, macro_argument_mentions, view, View, IDENT,
};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{initialized_region, jumps_stay_in_arm};
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "exchange_packed_native_uv";
const QUAD_S: &str = "exchange_native_quad_s_carriers";
const OUTLINED_QUAD_S: &str = "exchange_native_quad_tail_s_carriers";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, QUAD_S, OUTLINED_QUAD_S],
    needs: &["source", "name", "header"],
    order: 131,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn plain_local(
    part: &View,
    name: &[char],
    types: &str,
    first: usize,
    last: usize,
) -> Option<usize> {
    let spelling: String = name.iter().collect();
    let declaration = re_m(&format!(r"^[ \t]*(?:{types})[ \t]+({spelling});\r?$"));
    let sites: Vec<_> = finditer(&declaration, &part.clean, part.opening + 1, first)
        .into_iter()
        .filter(|m| {
            let at = span(m, 0).0;
            enclosing_block(&part.clean, at as isize, part.opening as isize)
                .and_then(|begin| usize::try_from(begin).ok())
                .and_then(|begin| close(&part.clean, begin, '{', '}'))
                .is_some_and(|end| last < end)
        })
        .collect();
    let [site] = &sites[..] else { return None };
    let binding = span(site, 1).0 - part.opening - 1;
    declarators(part.body(), name)
        .into_iter()
        .all(|other| {
            let at = other + part.opening + 1;
            other == binding
                || at > last
                || enclosing_block(&part.clean, at as isize, part.opening as isize)
                    .and_then(|begin| usize::try_from(begin).ok())
                    .and_then(|begin| close(&part.clean, begin, '{', '}'))
                    .is_some_and(|end| end <= first)
        })
        .then_some(binding + part.opening + 1)
}

// The inline form has a typed S argument followed by the other native
// vertex fields. Match the parameter it actually writes to the S member.
fn native_tail_helpers(context: &[char], macros: &BTreeSet<Text>) -> Vec<String> {
    let definition = re_m(&format!(
        concat!(
            r"^[ \t]*static[ \t]+(?:__inline__|inline)[ \t]+void[ \t]+({id})\(",
            r"{id}[ \t]*\*[ \t]*({id}),[ \t]*s16[ \t]+({id}),[ \t]*s16[ \t]+{id},",
            r"[ \t]*u16[ \t]+{id},[ \t]*u16[ \t]+{id},[ \t]*u16[ \t]+{id},",
            r"[ \t]*u8[ \t]+{id},[ \t]*s16[ \t]+{id}\)[ \t]*\{{[ \t]*\r?\n",
            r"[ \t]*\2->s[ \t]*=[ \t]*\3;\r?$"
        ),
        id = IDENT,
    ));
    let words = re(IDENT);
    finditer(&definition, context, 0, context.len())
        .into_iter()
        .filter_map(|hit| {
            let text = group(context, &hit, 0);
            (!words.find_all(text).iter().any(|word| macros.contains(group(text, word, 0))))
                .then(|| group(context, &hit, 1).iter().collect())
        })
        .collect()
}

// Two S coordinates may use the same bounded type even when one carrier
// has arm scope and the other is a reused function local.
fn quad_s_swaps(
    source: &[char],
    part: &View,
    ranges: &[(usize, usize)],
    switch: usize,
    cursors: &[String],
    tail_helpers: &[String],
    local_value: &impl Fn(&[char]) -> bool,
    only_pair: Option<(&[char], &[char])>,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let outlined = !tail_helpers.is_empty();
    let shape = if outlined {
        concat!(
            r"^[ \t]*({id}) = \(?\(({id}) >> 8\) \* 0x10\)?;\r?\n",
            r"[ \t]*{id}(?:\.{id})? = \(?\(\2 & 0xFF\) \* 0x10\)?;\r?$",
        )
    } else {
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\2 & 0xFF\) \* 0x10\);\r?$",
        )
    };
    let scale = re_m(&shape.replace("{id}", IDENT));
    let scopes: Vec<_> = ranges.iter().map(|&(a, b)| (a, b, switch)).collect();
    let mut result = Vec::new();
    for &(a, b) in ranges {
        let arm = (a, b, switch);
        for cursor in cursors {
            let store = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = \(s16\) ({IDENT});\r?$"
            ));
            let captures = finditer(&scale, clean, a, b);
            let mut stores: Vec<_> = finditer(&store, clean, a, b)
                .into_iter()
                .map(|hit| (span(&hit, 1), false))
                .collect();
            for helper in tail_helpers {
                let call = re_m(&format!(
                    r"^[ \t]*{helper}\({cursor},[ \t]*({IDENT}),[^;\r\n]+\);\r?$"
                ));
                stores.extend(
                    finditer(&call, clean, a, b)
                        .into_iter()
                        .map(|hit| (span(&hit, 1), true)),
                );
            }
            let mut lanes = Vec::new();
            for capture in &captures {
                let value = group(clean, capture, 1);
                let raw = group(clean, capture, 2);
                let write = span(capture, 1);
                let (start, end) = span(capture, 0);
                if (outlined && clean[start..end].split(|&c| c == '\n').any(|line| {
                    line.iter().filter(|&&c| c == '(').count()
                        != line.iter().filter(|&&c| c == ')').count()
                }))
                    || !local_value(value)
                    || !local_value(raw)
                    || plain_local(part, raw, "u16", write.0, span(capture, 0).1).is_none()
                {
                    continue;
                }
                let reads = stores
                    .iter()
                    .copied()
                    .filter(|&((lo, hi), _)| lo > write.0 && &clean[lo..hi] == value)
                    .collect::<Vec<_>>();
                let [(consume, tail_call)] = reads.as_slice() else { continue };
                let consume = *consume;
                let Some(binding) = plain_local(part, value, "s16|u16|s32|u32", write.0, consume.0)
                else {
                    continue;
                };
                let spelling: String = value.iter().collect();
                let word = re(&format!(r"\b{spelling}\b"));
                if !finditer(&word, clean, a, b)
                    .into_iter()
                    .map(|m| span(&m, 0))
                    .filter(|&(start, _)| start != binding)
                    .eq([write, consume])
                {
                    continue;
                }
                let Some(region) = initialized_region(clean, arm, write.0, consume.0) else {
                    continue;
                };
                if binding < a {
                    let declarations = re(&format!(
                        r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
                    ));
                    if !independent_arms(part, ranges, value, binding, &word, &declarations) {
                        continue;
                    }
                } else if !enclosing_block(clean, binding as isize, a as isize)
                    .and_then(|open| usize::try_from(open).ok())
                    .and_then(|open| close(clean, open, '{', '}'))
                    .is_some_and(|end| end <= b)
                {
                    continue;
                }
                if !jumps_stay_in_arm(
                    clean,
                    part.opening,
                    part.end,
                    &scopes,
                    &BTreeSet::new(),
                    arm,
                    &[region],
                ) {
                    continue;
                }
                lanes.push((value, raw, write, consume, binding, *tail_call));
            }
            for (i, &(left, left_raw, left_write, left_read, left_binding, left_tail)) in
                lanes.iter().enumerate()
            {
                for &(right, right_raw, right_write, right_read, right_binding, right_tail)
                    in &lanes[i + 1..]
                {
                    let shared_scope = |value: &[char], binding| {
                        plain_local(part, value, "s16|u16|s32|u32", left_write.0, right_read.0)
                            == Some(binding)
                    };
                    if only_pair.is_some_and(|(a, b)| {
                        (left, right) != (a, b) && (left, right) != (b, a)
                    }) || left_tail || right_tail != outlined || left_raw == right_raw
                        || !shared_scope(left, left_binding)
                        || !shared_scope(right, right_binding)
                        || left_read.0 <= right_write.0
                        || left_read.0 >= right_read.0
                    {
                        continue;
                    }
                    let changes = [
                        (left_write, right),
                        (left_read, right),
                        (right_write, left),
                        (right_read, left),
                    ]
                    .map(|((lo, hi), value)| (lo, hi, value.to_vec()));
                    let family = if outlined { OUTLINED_QUAD_S } else { QUAD_S };
                    result.push((cs(family), edit(source, &changes)));
                    if result.len() == 12 {
                        return result;
                    }
                }
            }
        }
    }
    result
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    variants_for_pair(source, name, header, None)
}

pub(super) fn outlined_pair_variants(
    source: &[char], name: &[char], header: &[char], pair: (&[char], &[char]),
) -> Vec<Text> {
    variants_for_pair(source, name, header, Some(pair))
        .into_iter()
        .map(|(_, code)| code)
        .collect()
}

fn variants_for_pair(
    source: &[char], name: &[char], header: &[char], only_pair: Option<(&[char], &[char])>,
) -> Vec<(Text, Text)> {
    if !contains(source, " & 0xFF) * 0x10") || !contains(source, " + 8) = (s16)") {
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
    let defs = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let names: BTreeSet<Text> = finditer(&defs, &context, 0, context.len())
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#|\b(?:asm|__asm__|typedef)\b")
            .search(part.body(), 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:u8|s16|u16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || ["u8", "s16", "u16", "s32", "u32", "t"]
            .iter()
            .any(|key| names.contains(&cs(key)))
        || [
            ("u8", 8, false),
            ("s16", 16, true),
            ("u16", 16, false),
            ("s32", 32, true),
            ("u32", 32, false),
        ]
        .into_iter()
        .any(|(ty, bits, signed)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
        })
    {
        return vec![];
    }
    let scales = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*({id}) = \(\(\2 & 0xFF\) \* 0x10\);\r?$"
        ),
        id = IDENT
    ));
    let mention = |word: &[char]| re(&format!(r"\b{}\b", word.iter().collect::<String>()));
    let local_value = |value: &[char]| {
        !names.contains(value)
            && mention(value).search(&context, 0).is_none()
            && !address_taken(part.body(), value)
            && !macro_argument_mentions(&context, part.body(), &mention(value))
    };
    let cursors = texture_cursors(source, clean, header, part.opening, part.end);
    let mut result = Vec::new();
    let mut quad_swaps = Vec::new();
    let mut outlined_swaps = Vec::new();
    let mut tail_helpers = native_tail_helpers(&context, &names);
    tail_helpers.retain(|name| declarators(part.body(), &cs(name)).is_empty());
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else {
            continue;
        };
        if only_pair.is_none() && quad_swaps.len() < 12 {
            quad_swaps.extend(quad_s_swaps(
                source,
                &part,
                &ranges,
                switch,
                &cursors,
                &[],
                &local_value,
                None,
            ));
        }
        if !tail_helpers.is_empty() && outlined_swaps.len() < 12 {
            outlined_swaps.extend(quad_s_swaps(
                source, &part, &ranges, switch, &cursors, &tail_helpers, &local_value, only_pair,
            ));
        }
        if only_pair.is_some() {
            continue;
        }
        let scopes: Vec<_> = ranges.iter().map(|&(a, b)| (a, b, switch)).collect();
        for &(a, b) in &ranges {
            for pair in finditer(&scales, clean, a, b) {
                let high = group(clean, &pair, 1);
                let raw = group(clean, &pair, 2);
                let low = group(clean, &pair, 3);
                let (first, second) = span(&pair, 0);
                if high == low
                    || raw == high
                    || raw == low
                    || ![high, low, raw].into_iter().all(local_value)
                    || plain_local(&part, raw, "u16", first, second).is_none()
                {
                    continue;
                }
                for cursor in &cursors {
                    let publication = re_m(&format!(
                        concat!(
                            r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = \(s16\) ({high});\r?\n",
                            r"[ \t]*{cursor}->t = \(s16\) ({low});\r?$"
                        ),
                        cursor = cursor,
                        high = high.iter().collect::<String>(),
                        low = low.iter().collect::<String>()
                    ));
                    let stores = finditer(&publication, clean, second, b);
                    let [store] = &stores[..] else { continue };
                    let last = span(store, 0).1;
                    let arm = (a, b, switch);
                    let Some(region) = initialized_region(clean, arm, span(&pair, 1).0, last)
                    else {
                        continue;
                    };
                    let same_live_range = |value: &[char], def, consume| {
                        let spelling: String = value.iter().collect();
                        let word = mention(value);
                        let declarations = re(&format!(
                            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{spelling}\b[ \t]*(?=[,;=)\[])"
                        ));
                        finditer(&word, clean, a, b)
                            .iter()
                            .map(|m| span(m, 0))
                            .eq([def, consume])
                            && plain_local(&part, value, "s16|u16|s32|u32", first, last)
                                .is_some_and(|outer| {
                                    independent_arms(
                                        &part,
                                        &ranges,
                                        value,
                                        outer,
                                        &word,
                                        &declarations,
                                    )
                                })
                            && arm_flow(&clean[a..b], value).is_some_and(|(flow, offset)| {
                                confines_live_range(
                                    &flow,
                                    value,
                                    offset + first - a,
                                    offset + last - a,
                                )
                            })
                    };
                    // The source word is an unsigned halfword, so both scaled
                    // bytes fit every admitted carrier without narrowing.
                    if !same_live_range(high, span(&pair, 1), span(store, 1))
                        || !same_live_range(low, span(&pair, 3), span(store, 2))
                        || !jumps_stay_in_arm(
                            clean,
                            part.opening,
                            part.end,
                            &scopes,
                            &BTreeSet::new(),
                            arm,
                            &[region],
                        )
                    {
                        continue;
                    }
                    let changes = [
                        (span(&pair, 1), low),
                        (span(&pair, 3), high),
                        (span(store, 1), low),
                        (span(store, 2), high),
                    ]
                    .map(|((lo, hi), value)| (lo, hi, value.to_vec()));
                    result.push((cs(FAMILY), edit(source, &changes)));
                    if result.len() == 12 {
                        result.extend(quad_swaps.into_iter().take(12));
                        result.extend(outlined_swaps.into_iter().take(12));
                        return result;
                    }
                }
            }
        }
    }
    result.extend(quad_swaps.into_iter().take(12));
    result.extend(outlined_swaps.into_iter().take(12));
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "exchange_packed_native_uv.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, code)| tuple(&[s(family), s(code)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    const HEADER: &str = "typedef unsigned char u8; typedef signed short s16; typedef unsigned short u16;\n        typedef signed int s32; typedef unsigned int u32;\n";
    const SOURCE: &str = r#"typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
void draw(s32 type, u16 *words) {
s32 horizontal;
u16 vertical;
u16 packed;
switch (type) {
case 2:
{
packed = words[0];
horizontal = ((packed >> 8) * 0x10);
vertical = ((packed & 0xFF) * 0x10);
*(s16 *)((u8 *)out + 8) = (s16) horizontal;
out->t = (s16) vertical;
}
break;
case 3:
{
u16 horizontal;
horizontal = words[1];
out->s = (s16) horizontal;
}
break;
}
}
"#;

    #[test]
    fn exchanges_coordinates_in_one_arm_even_with_a_homonym_in_another() {
        let got = variants(&cs(SOURCE), &cs("draw"), &cs(HEADER));
        assert_eq!(got.len(), 1);
        let child: String = got[0].1.iter().collect();
        assert!(child.contains("vertical = ((packed >> 8) * 0x10);"));
        assert!(child.contains("horizontal = ((packed & 0xFF) * 0x10);"));
        assert!(child.contains("*(s16 *)((u8 *)out + 8) = (s16) vertical;"));
        assert!(child.contains("out->t = (s16) horizontal;"));
        assert!(child.ends_with("out->s = (s16) horizontal;\n}\nbreak;\n}\n}\n"));
    }

    #[test]
    fn rejects_unbounded_or_escaped_values_and_a_goto_into_the_pair() {
        for bad in [
            SOURCE.replace("u16 packed;", "s16 packed;"),
            SOURCE.replace("u16 vertical;", "u8 vertical;"),
            SOURCE.replace("out->s = (s16) horizontal;", "out->s = (s16) vertical;"),
            SOURCE.replace("\n}\n}\n", "\n}\nuse(vertical);\n}\n"),
            SOURCE.replace(
                "out->t = (s16) vertical;",
                "out->t = (s16) vertical;\nuse(&horizontal);",
            ),
            SOURCE
                .replace("vertical = ((packed", "enter:\nvertical = ((packed")
                .replace("horizontal = words[1];", "goto enter;"),
        ] {
            assert!(variants(&cs(&bad), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }

    fn quad_s_fixture() -> String {
        SOURCE
            .replace("u16 packed;\n", "u16 packed;\nu16 thirdPacked;\nu16 thirdS;\nu16 thirdT;\n")
            .replace("s32 horizontal;\n", "")
            .replace("packed = words[0];", "s16 horizontal;\npacked = words[0];\nthirdPacked = words[2];")
            .replace("vertical = ((packed & 0xFF) * 0x10);",
                "vertical = ((packed & 0xFF) * 0x10);\nthirdS = ((thirdPacked >> 8) * 0x10);\nthirdT = ((thirdPacked & 0xFF) * 0x10);")
            .replace("out->t = (s16) vertical;\n",
                "out->t = (s16) vertical;\nout++;\n*(s16 *)((u8 *)out + 8) = (s16) thirdS;\nout->t = (s16) thirdT;\n")
    }

    #[test]
    fn trades_two_native_s_coordinates_between_arm_and_function_scope() {
        let source = quad_s_fixture();
        let got = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        let child: String = got
            .iter()
            .find(|(family, _)| family == &cs(QUAD_S))
            .expect("S exchange")
            .1
            .iter()
            .collect();
        assert!(child.contains("thirdS = ((packed >> 8) * 0x10);"));
        assert!(child.contains("horizontal = ((thirdPacked >> 8) * 0x10);"));
        assert!(child.contains("*(s16 *)((u8 *)out + 8) = (s16) thirdS;\nout->t = (s16) vertical;"));
        assert!(
            child.contains("*(s16 *)((u8 *)out + 8) = (s16) horizontal;\nout->t = (s16) thirdT;")
        );
    }

    fn outlined_quad_s_fixture() -> String {
        quad_s_fixture()
            .replace("extern Vertex *out;", concat!(
                "extern Vertex *out;\n",
                "static __inline__ void publishTail(Vertex *vertex, s16 s, s16 t, u16 red, u16 green, u16 blue, u8 alpha, s16 z) {\n",
                "vertex->s = s;\nvertex->t = t;\nvertex->rg = (red << 8) + green;\n",
                "vertex->ba = (blue << 8) + alpha;\nvertex->z = z;\n}\n",
            ))
            .replace("u16 vertical;", "struct { u16 value; } lateral;")
            .replace("vertical = ((packed", "lateral.value = ((packed")
            .replace("(s16) vertical;", "(s16) lateral.value;")
            .replace("thirdS = ((thirdPacked >> 8) * 0x10);", "thirdS = (thirdPacked >> 8) * 0x10;")
            .replace("thirdT = ((thirdPacked & 0xFF) * 0x10);", "thirdT = (thirdPacked & 0xFF) * 0x10;")
            .replace(
                "*(s16 *)((u8 *)out + 8) = (s16) thirdS;\nout->t = (s16) thirdT;",
                "publishTail(out, thirdS, thirdT, 0, 0, 0, 0, 0);",
            )
    }

    #[test]
    fn exchanges_a_direct_s_store_with_the_outlined_tail_s_argument() {
        let source = outlined_quad_s_fixture();
        let got = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        let expected = source
            .replace("horizontal = ((packed", "thirdS = ((packed")
            .replace("thirdS = (thirdPacked", "horizontal = (thirdPacked")
            .replace("= (s16) horizontal;\nout->t", "= (s16) thirdS;\nout->t")
            .replace("publishTail(out, thirdS,", "publishTail(out, horizontal,");
        assert_eq!(
            got.iter().filter(|(family, _)| family == &cs(OUTLINED_QUAD_S)).collect::<Vec<_>>(),
            vec![&(cs(OUTLINED_QUAD_S), cs(&expected))]
        );

        for bad in [
            source.replace("vertex->s = s;", "vertex->s = t;"),
            source.replace("publishTail(out, thirdS,", "someOtherCall(out, thirdS,"),
            source.replace("publishTail(out, thirdS, thirdT,", "publishTail(out, thirdS, thirdS,"),
            source.replace("u16 thirdPacked;", "s16 thirdPacked;"),
            source.replace("\n}\n}\n", "\n}\nuse(thirdS);\n}\n"),
        ] {
            assert!(!variants(&cs(&bad), &cs("draw"), &cs(HEADER))
                .iter()
                .any(|(family, _)| family == &cs(OUTLINED_QUAD_S)));
        }
    }

    #[test]
    fn rejects_a_read_of_the_previous_s_coordinate_after_the_switch() {
        let source = quad_s_fixture().replace("\n}\n}\n", "\n}\nuse(thirdS);\n}\n");
        let got = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(!got.iter().any(|(family, _)| family == &cs(QUAD_S)));
    }

    #[test]
    fn rejects_trading_a_carrier_declared_after_the_other_capture() {
        let source = quad_s_fixture().replace("u16 thirdS;\n", "").replace(
            "thirdS = ((thirdPacked",
            "u16 thirdS;\nthirdS = ((thirdPacked",
        );
        let got = variants(&cs(&source), &cs("draw"), &cs(HEADER));
        assert!(!got.iter().any(|(family, _)| family == &cs(QUAD_S)));
    }
}
