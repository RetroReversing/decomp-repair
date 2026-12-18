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
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, QUAD_S],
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

// Two S coordinates may use the same bounded type even when one carrier
// has arm scope and the other is a reused function local.
fn quad_s_swaps(
    source: &[char],
    part: &View,
    ranges: &[(usize, usize)],
    switch: usize,
    cursors: &[String],
    local_value: &impl Fn(&[char]) -> bool,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let scale = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(\(({id}) >> 8\) \* 0x10\);\r?\n",
            r"[ \t]*{id} = \(\(\2 & 0xFF\) \* 0x10\);\r?$"
        ),
        id = IDENT,
    ));
    let scopes: Vec<_> = ranges.iter().map(|&(a, b)| (a, b, switch)).collect();
    let mut result = Vec::new();
    for &(a, b) in ranges {
        let arm = (a, b, switch);
        for cursor in cursors {
            let store = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = \(s16\) ({IDENT});\r?$"
            ));
            let captures = finditer(&scale, clean, a, b);
            let stores = finditer(&store, clean, a, b);
            let mut lanes = Vec::new();
            for capture in &captures {
                let value = group(clean, capture, 1);
                let raw = group(clean, capture, 2);
                let write = span(capture, 1);
                if !local_value(value)
                    || !local_value(raw)
                    || plain_local(part, raw, "u16", write.0, span(capture, 0).1).is_none()
                {
                    continue;
                }
                let reads = stores
                    .iter()
                    .filter(|m| span(m, 1).0 > write.0 && group(clean, m, 1) == value)
                    .collect::<Vec<_>>();
                let [read] = &reads[..] else { continue };
                let consume = span(read, 1);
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
                lanes.push((value, raw, write, consume, binding));
            }
            for (i, &(left, left_raw, left_write, left_read, left_binding)) in
                lanes.iter().enumerate()
            {
                for &(right, right_raw, right_write, right_read, right_binding) in &lanes[i + 1..] {
                    let shared_scope = |value: &[char], binding| {
                        plain_local(part, value, "s16|u16|s32|u32", left_write.0, right_read.0)
                            == Some(binding)
                    };
                    if left_raw == right_raw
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
                    result.push((cs(QUAD_S), edit(source, &changes)));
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
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else {
            continue;
        };
        if quad_swaps.len() < 12 {
            quad_swaps.extend(quad_s_swaps(
                source,
                &part,
                &ranges,
                switch,
                &cursors,
                &local_value,
            ));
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
                        return result;
                    }
                }
            }
        }
    }
    result.extend(quad_swaps.into_iter().take(12));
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
