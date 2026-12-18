//! Reuse a projected coordinate after the base draw and offer the sibling's packed-store order.
use super::case_temporary_repairs::switches;
use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, macro_argument_mentions, view, View, IDENT,
};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span, Edit};
use super::reorder_vertex_texture_halfwords::normalizers;
use super::reuse_disjoint_color_scalar::jumps_stay_in_arm;
use super::vertex_texture_scalar_stores::texture_cursors;
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
type Span = (usize, usize);
const FAMILY: &str = "reuse_projected_overlay_second_s";
pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 118,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(text: &[char]) -> String {
    text.iter().collect()
}

fn bounded_color_inputs(
    part: &View,
    context: &[char],
    names: &BTreeSet<Text>,
    values: [&[char]; 4],
    at: usize,
) -> bool {
    values.into_iter().enumerate().all(|(index, value)| {
        let name = spelling(value);
        let mention = re(&format!(r"\b{name}\b"));
        if names.contains(value)
            || address_taken(part.body(), value)
            || mention.search(context, 0).is_some()
            || macro_argument_mentions(context, part.body(), &mention)
        {
            return false;
        }
        let declaration = if index == 3 {
            format!(r"^[ \t]*struct\s*\{{\s*u8\s+value\s*;\s*\}}\s+{name};\r?$")
        } else {
            format!(r"^[ \t]*[su]16\s+{name};\r?$")
        };
        let declarations = finditer(&re_m(&declaration), &part.clean, part.opening + 1, part.end);
        let [decl] = &declarations[..] else {
            return false;
        };
        let (start, end) = span(decl, 0);
        end <= at
            && super::c_scan::enclosing_block(&part.clean, start as isize, part.opening as isize)
                .filter(|&scope| scope >= 0)
                .and_then(|scope| close(&part.clean, scope as usize, '{', '}'))
                .is_some_and(|end| at < end)
    })
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 2) * 0x10;") || !contains(source, "->rg = (s16)") {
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
    let defs = re_m(&format!(
        r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b[^\r\n]*"
    ));
    let definitions = finditer(&defs, &context, 0, context.len());
    let names: BTreeSet<Text> = definitions
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let readers: Vec<_> = definitions
        .iter()
        .filter(|m| group(&context, m, 1) == cs("M2C_FIELD"))
        .collect();
    let [reader] = &readers[..] else {
        return vec![];
    };
    if group(&context, reader, 0)
        != cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))")
        || contains(&context, "##")
        || re_m(r"^[ \t]*#|\b(?:typedef|asm|__asm__|setjmp|longjmp)\b")
            .search(part.body(), 0)
            .is_some()
        || [
            "s8", "u8", "s16", "u16", "s32", "u32", "value", "s", "t", "ba", "rg",
        ]
        .iter()
        .any(|name| names.contains(&cs(name)))
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|u8|s16|u16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [
            ("s8", 8, true),
            ("u8", 8, false),
            ("s16", 16, true),
            ("u16", 16, false),
            ("s32", 32, true),
            ("u32", 32, false),
        ]
        .into_iter()
        .any(|(ty, size, signed)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((size, signed))
        })
    {
        return vec![];
    }
    let narrow = normalizers(&context, &names);
    let helper_def = re(&format!(
        concat!(
            r"\bstatic\s+(?:__inline__|inline)\s+void\s+({id})\s*\(\s*s16\s*\*\s*({id})\s*,",
            r"\s*s16\s*\*\s*({id})\s*,\s*s16\s+({id})\s*,\s*s16\s+({id})\s*\)\s*",
            r"\{{\s*\*\2\s*=\s*\4\s*;\s*\*\3\s*=\s*\5\s*;\s*\}}"
        ),
        id = IDENT
    ));
    let helper_names: BTreeSet<Text> = finditer(&helper_def, &context, 0, context.len())
        .iter()
        .filter_map(|m| {
            let tokens = re(IDENT).find_all(group(&context, m, 0));
            if tokens
                .iter()
                .any(|t| names.contains(group(group(&context, m, 0), t, 0)))
            {
                return None;
            }
            let arguments: BTreeSet<_> = (2..=5).map(|i| group(&context, m, i)).collect();
            (arguments.len() == 4).then(|| group(&context, m, 1).to_vec())
        })
        .collect();
    let capture = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, 2\) \* 0x10;\r?$"
    ));
    let gate_re = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{"));
    let mention = |name: &[char]| re(&format!(r"\b{}\b", spelling(name)));
    let clean_binding = |binding: &[char]| {
        !names.contains(binding)
            && !address_taken(part.body(), binding)
            && mention(binding).search(&context, 0).is_none()
            && !macro_argument_mentions(&context, part.body(), &mention(binding))
    };
    let mut result = Vec::new();
    for cursor in texture_cursors(source, clean, header, part.opening, part.end) {
        let normalized_s = re_m(&format!(
            r"^[ \t]*{cursor}->s = ({IDENT})\(({IDENT})\);\r?$"
        ));
        let helper_use = re_m(&format!(
            r"^[ \t]*({IDENT})\(&{cursor}->s, &{cursor}->t, ({IDENT}), {IDENT}\);\r?$"
        ));
        let colors = re_m(&format!(
            concat!(
                r"^([ \t]*{cursor}->rg = \(s16\) \(({id}) \+ \(\(s32\) \(({id}) << 0x10\) >> 8\)\);)(\r?\n)",
                r"([ \t]*{cursor}->ba = \(s16\) \(\(\(s32\) \(\(\(u16\)({id})\) << 0x10\) >> 8\) \+ ({id})\.value\);)\r?$"
            ),
            id = IDENT,
            cursor = cursor
        ));
        for (start, end) in switches(clean, part.opening, part.end) {
            let Some(ranges) = arms(clean, start, end) else {
                continue;
            };
            let scopes: Vec<_> = ranges.iter().map(|&(a, b)| (a, b, start)).collect();
            for &(a, b) in &ranges {
                let gates = finditer(&gate_re, clean, a, b);
                let [only] = &gates[..] else { continue };
                let (gate, brace_end) = span(only, 0);
                let Some(overlay_end) = close(clean, brace_end - 1, '{', '}') else {
                    continue;
                };
                let base_reads = finditer(&capture, clean, a, gate);
                let overlay_reads = finditer(&capture, clean, brace_end, overlay_end);
                let ([base], [over]) = (&base_reads[..], &overlay_reads[..]) else {
                    continue;
                };
                // A later read may sit in a nested emission block. Its new
                // definition must still run on every entry to the overlay.
                if super::c_scan::enclosing_block(
                    clean,
                    span(over, 0).0 as isize,
                    (brace_end - 1) as isize,
                ) != Some((brace_end - 1) as isize)
                {
                    continue;
                }
                let donor = group(clean, base, 1);
                let removed = group(clean, over, 1);
                let scratch = group(clean, base, 2);
                if group(clean, over, 2) != scratch
                    || names.contains(scratch)
                    || donor == removed
                    || !clean_binding(donor)
                    || !clean_binding(removed)
                {
                    continue;
                }
                let donor_decl = re_m(&format!(r"^[ \t]*s16 {};(?:\r?\n)", spelling(donor)));
                let removed_decl = re_m(&format!(r"^[ \t]*s16 {};(?:\r?\n)", spelling(removed)));
                let mut retired = finditer(&removed_decl, clean, part.opening + 1, start);
                let declared = finditer(&donor_decl, clean, a, span(base, 0).0);
                let ([decl], Some(retire)) = (&declared[..], retired.pop()) else {
                    continue;
                };
                if !retired.is_empty()
                    || super::c_scan::enclosing_block(clean, span(decl, 0).0 as isize, a as isize)
                        .filter(|&scope| scope >= 0)
                        .and_then(|scope| close(clean, scope as usize, '{', '}'))
                        .is_none_or(|stop| stop <= overlay_end)
                {
                    continue;
                }
                let base_stores = finditer(&helper_use, clean, span(base, 0).1, gate);
                let later_stores = finditer(&normalized_s, clean, span(over, 0).1, overlay_end);
                let matching_base: Vec<_> = base_stores
                    .iter()
                    .filter(|m| {
                        group(clean, m, 2) == donor && helper_names.contains(group(clean, m, 1))
                    })
                    .collect();
                let matching_later: Vec<_> = later_stores
                    .iter()
                    .filter(|m| {
                        group(clean, m, 2) == removed && narrow.contains(group(clean, m, 1))
                    })
                    .collect();
                let ([set_base], [set_overlay]) = (&matching_base[..], &matching_later[..]) else {
                    continue;
                };
                let owns_mentions = |binding: &[char],
                                     owner_start: usize,
                                     owner_end: usize,
                                     locations: [Span; 3]| {
                    let actual = finditer(&mention(binding), clean, owner_start, owner_end);
                    actual.len() == locations.len()
                        && actual.iter().all(|m| {
                            let (lo, hi) = span(m, 0);
                            locations.iter().any(|&(x, y)| x <= lo && hi <= y)
                        })
                };
                if !owns_mentions(
                    donor,
                    a,
                    b,
                    [span(decl, 0), span(base, 1), span(set_base, 2)],
                ) || !owns_mentions(
                    removed,
                    part.opening + 1,
                    part.end,
                    [span(&retire, 0), span(over, 1), span(set_overlay, 2)],
                ) {
                    continue;
                }
                let target_edits = [
                    (span(&retire, 0).0, span(&retire, 0).1, vec![]),
                    (span(over, 1).0, span(over, 1).1, donor.to_vec()),
                    (
                        span(set_overlay, 2).0,
                        span(set_overlay, 2).1,
                        donor.to_vec(),
                    ),
                ];
                for &(other, stop) in &ranges {
                    if a == other {
                        continue;
                    }
                    let other_gates = finditer(&gate_re, clean, other, stop);
                    let [other_gate] = &other_gates[..] else {
                        continue;
                    };
                    let end_base = span(other_gate, 0).0;
                    if !finditer(&capture, clean, other, end_base)
                        .iter()
                        .any(|m| group(clean, m, 2) == scratch)
                    {
                        continue;
                    }
                    for pair in finditer(&colors, clean, other, end_base) {
                        let first = span(&pair, 1);
                        let second = span(&pair, 5);
                        let regions = [
                            (span(over, 0).0, span(set_overlay, 0).1),
                            (first.0, second.1),
                        ];
                        if !bounded_color_inputs(
                            &part,
                            &context,
                            &names,
                            [
                                group(clean, &pair, 2),
                                group(clean, &pair, 3),
                                group(clean, &pair, 6),
                                group(clean, &pair, 7),
                            ],
                            first.0,
                        ) || !jumps_stay_in_arm(
                            clean,
                            part.opening,
                            part.end,
                            &scopes,
                            &BTreeSet::from([(other, stop, start)]),
                            (a, b, start),
                            &regions,
                        ) || source[first.0..second.1] != clean[first.0..second.1]
                        {
                            continue;
                        }
                        let mut edits: Vec<Edit> = target_edits.to_vec();
                        edits.extend([
                            (first.0, first.1, source[second.0..second.1].to_vec()),
                            (second.0, second.1, source[first.0..first.1].to_vec()),
                        ]);
                        result.push((cs(FAMILY), edit(source, &edits)));
                        if result.len() == 12 {
                            return result;
                        }
                    }
                }
            }
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_projected_overlay_second_s.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, source)| tuple(&[s(family), s(source)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8;\n        typedef signed short s16; typedef unsigned short u16;\n        typedef signed int s32; typedef unsigned int u32;\n";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Vertex;
extern Vertex *out;
extern u8 *texture;
static __inline__ s16 narrow(s32 x) {
    return (s16)(u16)x;
}
static __inline__ void uv(s16 *sOut, s16 *tOut, s16 s, s16 t) {
    *sOut = s;
    *tOut = t;
}
void draw(s32 kind, s32 mode) {
s16 overlayS;
u16 red;
u16 green;
u16 blue;
struct { u8 value; } alpha;
switch (kind) {
case 1: {
s16 baseS;
baseS = M2C_FIELD(texture, u8 *, 2) * 0x10;
red = 1;
green = 2;
blue = 3;
alpha.value = 4;
out->s = narrow(baseS);
out->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
out->ba = (s16) (((s32) (((u16)blue) << 0x10) >> 8) + alpha.value);
if (mode != 0x60) {
    out++;
}
}
break;
case 3: {
s16 secondS;
s16 secondT;
secondT = 4;
secondS = M2C_FIELD(texture, u8 *, 2) * 0x10;
uv(&out->s, &out->t, secondS, secondT);
out++;
if (mode != 0x60) {
overlayS = M2C_FIELD(texture, u8 *, 2) * 0x10;
out->s = narrow(overlayS);
}
}
break;
}
}
"#;

    #[test]
    fn reuses_overlay_binding_and_swaps_the_sibling_stores() {
        let got = variants(&cs(SOURCE), &cs("draw"), &cs(HEADER));
        assert_eq!(got.len(), 1);
        let child = spelling(&got[0].1);
        assert!(!child.contains("overlayS"));
        assert_eq!(child.matches("secondS = M2C_FIELD").count(), 2);
        assert!(child.contains("out->s = narrow(secondS);"));
        assert!(child.find("out->ba").unwrap() < child.find("out->rg").unwrap());
    }

    #[test]
    fn rejects_escaped_values_wrong_helpers_and_another_scratch_buffer() {
        for bad in [
            SOURCE.replace(
                "out->s = narrow(overlayS);",
                "use(&secondS);\nout->s = narrow(overlayS);",
            ),
            SOURCE.replace("*sOut = s;", "*sOut = t;"),
            SOURCE.replace(
                "overlayS = M2C_FIELD(texture,",
                "overlayS = M2C_FIELD(other,",
            ),
            SOURCE.replace("out->ba = (s16)", "out->ba += (s16)"),
            SOURCE.replace(
                "out->s = narrow(overlayS);",
                "out->s = narrow(overlayS);\nconsume(overlayS);",
            ),
        ] {
            assert!(variants(&cs(&bad), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
