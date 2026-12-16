//! Exchange a bounded overlay red channel with the next vertex's texture coordinate.
use std::collections::BTreeSet;

use super::case_temporary_repairs::depth_at;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "exchange_overlay_red_coordinate";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 146,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xF800) >> 8);") || !contains(source, "->rg = (s16)") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let field = re_m(r"^#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
    let arch = cs("mips");
    if fields.len() != 1
        || group(&context, &fields[0], 0) != cs(FIELD)
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\btypedef\b")
            .search(part.body(), 0)
            .is_some()
        || [
            ("s8", (8, true), r"signed\s+char"),
            ("u8", (8, false), r"unsigned\s+char"),
            ("s16", (16, true), r"(?:signed\s+)?short(?:\s+int)?"),
            ("u16", (16, false), r"unsigned\s+short(?:\s+int)?"),
            ("s32", (32, true), r"(?:signed\s+int|int|signed)"),
            ("u32", (32, false), r"unsigned(?:\s+int)?"),
        ]
        .into_iter()
        .any(|(kind, width, primitive)| {
            re(&format!(r"\btypedef\s+{primitive}\s+{kind}\s*;"))
                .find_all(&context)
                .len()
                != 1
                || re_m(&format!(r"^[ \t]*#[ \t]*define[ \t]+{kind}\b"))
                    .search(&context, 0)
                    .is_some()
                || scalar(&cs(kind), &context, Some(&arch), &[]) != Some(width)
        })
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*").find_all(&context);
    let control = re(r"\b(?:goto|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if definitions
        .iter()
        .any(|hit| control.search(group(&context, hit, 0), 0).is_some())
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let outer = |value: &[char], kind: &str, at: usize, arm_start: usize| {
        let token = re(&format!(r"\b{}\b", spelling(value)));
        if address_taken(part.body(), value)
            || definitions
                .iter()
                .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
            || !declared(&part, value, at, &header)
                .is_some_and(|(ty, stars)| ty == cs(kind) && stars.is_empty())
        {
            return None;
        }
        let declaration = re_m(&format!(r"^[ \t]*{kind}[ \t]+({});\r?$", spelling(value)));
        let declarations: Vec<_> = finditer(&declaration, clean, part.opening + 1, arm_start)
            .iter()
            .map(|hit| span(hit, 1).0)
            .filter(|&at| depth_at(clean, part.opening + 1, at) == 0)
            .collect();
        let [binding] = declarations.as_slice() else {
            return None;
        };
        Some(*binding)
    };
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let red = re_m(&format!(
        r"^[ \t]*({IDENT}) = \((u16)\) \(\(u32\) \({IDENT} & 0xF800\) >> 8\);\r?$"
    ));
    let location = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 3\) \* 0x10;\r?$"
    ));
    let mut result = vec![];
    for entry in finditer(&gate, clean, part.opening + 1, part.end) {
        let (opening, from) = span(&entry, 1);
        let Some(arm) = arm_at(&scopes, opening) else {
            continue;
        };
        let Some(end) = close(clean, opening, '{', '}') else {
            continue;
        };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|stop| arms(clean, arm.2, stop))
        else {
            continue;
        };
        for seed in finditer(&red, clean, from, end) {
            let color = group(clean, &seed, 1);
            let color_name = spelling(color);
            let color_at = span(&seed, 1);

            let Some(color_binding) = outer(color, "s32", color_at.0, arm.0) else {
                continue;
            };

            let pack = re_m(&format!(
                r"^[ \t]*({IDENT})->rg = \(s16\) \({IDENT} \+ \(\(s32\) \(({color_name}) << 0x10\) >> 8\)\);\r?$"
            ));
            let packs = finditer(&pack, clean, span(&seed, 0).1, end);
            let [read] = packs.as_slice() else { continue };
            let color_use = span(read, 2);
            let color_token = re(&format!(r"\b{color_name}\b"));
            let color_decls = re_m(&format!(r"^[ \t]*(?:s32|u16)[ \t]+({color_name});"));
            if finditer(&color_token, clean, from, end)
                .iter()
                .map(|hit| span(hit, 0))
                .ne([color_at, color_use])
                || !independent_arms(
                    &part,
                    &ranges,
                    color,
                    color_binding,
                    &color_token,
                    &color_decls,
                )
            {
                continue;
            }

            let Some(color_region) = initialized_region(clean, arm, color_at.0, color_use.0) else {
                continue;
            };
            let cursor = spelling(group(clean, read, 1));
            for load in finditer(&location, clean, span(&seed, 0).1, color_use.0) {
                let uv = group(clean, &load, 1);
                let uv_name = spelling(uv);
                let uv_at = span(&load, 1);

                let Some(uv_binding) = outer(uv, "s16", uv_at.0, arm.0) else {
                    continue;
                };

                let store = re_m(&format!(r"^[ \t]*{cursor}->t = ({uv_name});\r?$"));
                let stores = finditer(&store, clean, color_use.1, end);
                let [write] = stores.as_slice() else { continue };
                let uv_use = span(write, 1);
                let word = re(&format!(r"\b{uv_name}\b"));
                let uv_decls = re_m(&format!(r"^[ \t]*s16[ \t]+({uv_name});"));
                if finditer(&word, clean, from, end)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .ne([uv_at, uv_use])
                    || !independent_arms(&part, &ranges, uv, uv_binding, &word, &uv_decls)
                {
                    continue;
                }

                let Some(uv_region) = initialized_region(clean, arm, uv_at.0, uv_use.0) else {
                    continue;
                };
                let lifetime = |word: &[char], begin| {
                    arm_flow(&clean[arm.0..arm.1], word).is_some_and(|(flow, offset)| {
                        confines_live_range(
                            &flow,
                            word,
                            offset + begin - arm.0,
                            offset + end - arm.0,
                        )
                    })
                };
                if !lifetime(color, color_at.0)
                    || !lifetime(uv, uv_at.0)
                    || !jumps_stay_in_arm(
                        clean,
                        part.opening + 1,
                        part.end,
                        &scopes,
                        &BTreeSet::from([arm]),
                        arm,
                        &[color_region, uv_region],
                    )
                {
                    continue;
                }
                // Red is at most 248 and the coordinate is at most 4080.
                // Either signed binding represents both values exactly.

                let (cast_start, cast_end) = span(&seed, 2);
                let changes = [
                    (color_at.0, color_at.1, uv.to_vec()),
                    (cast_start, cast_end, cs("s16")),
                    (uv_at.0, uv_at.1, color.to_vec()),
                    (color_use.0, color_use.1, uv.to_vec()),
                    (uv_use.0, uv_use.1, color.to_vec()),
                ];
                if changes
                    .iter()
                    .all(|(a, b, _)| source[*a..*b] == clean[*a..*b])
                {
                    result.push((cs(FAMILY), edit(source, &changes)));
                }
            }
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "exchange_overlay_red_coordinate.variants" {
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

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef unsigned short u16; typedef int s32; typedef unsigned int u32;";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(int mode) {
s16 coordinate;
s32 red;
u16 encoded;
switch (mode) {
case 1:
{
if (mode != 0x60) {
encoded = 0xF8;
red = (u16) ((u32) (encoded & 0xF800) >> 8);
coordinate = M2C_FIELD(texture, u8 *, 3) * 0x10;
output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
output++;
output->t = coordinate;
}
}
break;
case 2:
{
u16 red;
red = 0;
output->rg = red;
coordinate = 0;
output->t = coordinate;
}
break;
}
}
"#;

    fn propose(src: &str) -> Vec<(Text, Text)> {
        variants(&cs(src), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn exchanges_bounded_values_and_preserves_another_arms_shadow() {
        let result = propose(SOURCE);
        assert_eq!(result.len(), 1);
        let candidate = spelling(&result[0].1);
        assert!(candidate.contains("coordinate = (s16) ((u32) (encoded & 0xF800) >> 8);"));
        assert!(candidate.contains("red = M2C_FIELD(texture, u8 *, 3) * 0x10;"));
        assert!(candidate.contains("coordinate << 0x10"));
        assert!(candidate.contains("output->t = red;"));
        assert!(candidate.contains("u16 red;\nred = 0;\noutput->rg = red;"));
    }

    #[test]
    fn refuses_an_escaping_address_or_live_read_before_initialization() {
        for (old, new) in [
            ("output++;", "save(&red);\noutput++;"),
            ("coordinate = 0;\noutput->t", "output->t"),
            ("red = (u16)", "if (mode & 1)\nred = (u16)"),
            ("encoded & 0xF800", "encoded & 0xFF00"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
}
