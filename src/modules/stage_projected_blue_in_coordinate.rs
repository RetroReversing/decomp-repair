//! Stage projected blue in the signed halfword whose coordinate can reuse the raw carrier.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "stage_projected_blue_in_coordinate";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 145,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x1F) * 8;") || !contains(source, ">= 0x100) ? 0xFF : (u16)") {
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
    let protected = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        address_taken(part.body(), word)
            || definitions
                .iter()
                .any(|hit| token.search(group(&context, hit, 0), 0).is_some())
    };
    let ordinary = |value: &[char], ty: &str, at: usize| {
        !protected(value)
            && declared(&part, value, at, &header)
                .is_some_and(|(kind, stars)| kind == cs(ty) && stars.is_empty())
    };
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let blue = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \({IDENT} & 0x1F\) \* 8;(\r?\n)"
    ));
    let load = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 5\) \* 0x10;\r?$"
    ));
    let gate = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) \{{\r?$"));
    let mut children = vec![];
    for seed in finditer(&blue, clean, part.opening + 1, part.end) {
        let (start, seed_end) = span(&seed, 0);
        let raw = group(clean, &seed, 2);
        let raw_name = spelling(raw);
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        if !ordinary(raw, "u16", start) || declarators(part.body(), raw).len() != 1 {
            continue;
        }
        let clamp = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n[ \t]*({id}) = \(s32\) \(\(s16\) ({raw}) \* ({id})\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n",
                r"([ \t]*)({raw}) = \(\(s16\) \1 >= 0x100\) \? 0xFF : \(u16\) \1;"
            ),
            id = IDENT,
            raw = raw_name
        ));
        let clamps = finditer(&clamp, clean, seed_end, arm.1);
        let [clip] = clamps.as_slice() else { continue };
        let temp = group(clean, clip, 1);
        let scale = group(clean, clip, 3);
        let scale_name = spelling(scale);
        let scale_seed = re_m(&format!(r"^[ \t]*{scale_name} = \*({IDENT});\r?$"));
        let reads = finditer(&scale_seed, clean, part.opening + 1, arm.0);
        let [read] = reads.as_slice() else { continue };
        let alters_scale = re(&format!(
            r"\b{scale_name}\s*(?:(?:[+*/&|^%-]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{scale_name}\b"
        ));
        if !ordinary(temp, "s32", span(clip, 0).0)
            || !ordinary(scale, "s32", span(clip, 0).0)
            || !declared(&part, group(clean, read, 1), span(read, 0).0, &header)
                .is_some_and(|(kind, stars)| kind == cs("s16") && stars == cs("*"))
            || locals
                .iter()
                .filter(|local| local.name(&part) == scale)
                .count()
                != 1
            || alters_scale.find_all(part.body()).len() != 1
        {
            continue;
        }
        let pack = re_m(&format!(
            r"^[ \t]*({IDENT})->ba = \(s16\) \({IDENT}(?:\.{IDENT})? \+ \(\(s32\) \(({raw_name}) << 0x10\) >> 8\)\);\r?$"
        ));
        let stores = finditer(&pack, clean, span(clip, 0).1, arm.1);
        let Some(store) = stores.first() else {
            continue;
        };
        let blue_use = span(store, 2);
        let cursor = spelling(group(clean, store, 1));
        let gates = finditer(&gate, clean, blue_use.1, arm.1);
        let Some(next) = gates.first() else { continue };
        let base_end = span(next, 0).0;
        let raw_token = re(&format!(r"\b{raw_name}\b"));
        let raw_uses = [span(&seed, 2), span(clip, 2), span(clip, 5), blue_use];
        if finditer(&raw_token, clean, arm.0, base_end)
            .iter()
            .map(|hit| span(hit, 0))
            .ne(raw_uses)
        {
            continue;
        }
        let Some(raw_region) = initialized_region(clean, arm, raw_uses[0].0, blue_use.0) else {
            continue;
        };
        for uv_load in finditer(&load, clean, span(clip, 0).1, blue_use.0) {
            let uv = group(clean, &uv_load, 1);
            let uv_name = spelling(uv);
            let coord_store = re_m(&format!(
                r"^[ \t]*(?:\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 10\)|{cursor}->t) = ({uv_name});\r?$"
            ));
            let writes = finditer(&coord_store, clean, blue_use.1, base_end);
            let [write] = writes.as_slice() else { continue };
            let uv_uses = [span(&uv_load, 1), span(write, 1)];
            let token = re(&format!(r"\b{uv_name}\b"));
            let declaration = re_m(&format!(r"^[ \t]*s16[ \t]+({uv_name});\r?\n"));
            let declarations = finditer(&declaration, clean, part.opening + 1, start);
            let [binding] = declarations.as_slice() else {
                continue;
            };
            let (bind_start, bind_end) = span(binding, 0);
            if raw == uv
                || !ordinary(uv, "s16", start)
                || declarators(part.body(), uv) != [span(binding, 1).0 - part.opening - 1]
                || finditer(&token, clean, bind_end.max(arm.0), base_end)
                    .iter()
                    .map(|hit| span(hit, 0))
                    .ne(uv_uses)
            {
                continue;
            }
            let Some(uv_region) = initialized_region(clean, arm, uv_uses[0].0, uv_uses[1].0) else {
                continue;
            };
            let Some(ranges) =
                close(clean, arm.2, '{', '}').and_then(|end| arms(clean, arm.2, end))
            else {
                continue;
            };
            if bind_start < arm.0
                && !independent_arms(&part, &ranges, uv, span(binding, 1).0, &token, &declaration)
            {
                continue;
            }
            let Some(raw_local) = locals.iter().find(|local| local.name(&part) == raw) else {
                continue;
            };
            let raw_declaration = re_m(&format!(r"^[ \t]*u16[ \t]+({raw_name});"));
            if raw_local.start < arm.0
                && !independent_arms(
                    &part,
                    &ranges,
                    raw,
                    raw_local.name_span.0,
                    &raw_token,
                    &raw_declaration,
                )
            {
                continue;
            }
            let mut arm_text = clean[arm.0..arm.1].to_vec();
            // Represent the coordinate as the flow pass's sole tracked binding
            // while retaining all original statement offsets.
            if bind_start >= arm.0 {
                arm_text[bind_start - arm.0..bind_end - arm.0].fill(' ');
            }
            let live_range = |word: &[char], begin: usize| {
                arm_flow(&arm_text, word).is_some_and(|(flow, offset)| {
                    confines_live_range(
                        &flow,
                        word,
                        offset + begin - arm.0,
                        offset + base_end - arm.0,
                    )
                })
            };
            if !live_range(raw, raw_uses[0].0)
                || !live_range(uv, uv_uses[0].0)
                || !jumps_stay_in_arm(
                    clean,
                    part.opening + 1,
                    part.end,
                    &scopes,
                    &BTreeSet::from([arm]),
                    arm,
                    &[raw_region, uv_region],
                )
            {
                continue;
            }
            let eol = spelling(group(clean, &seed, 3));
            let seed_indent = spelling(group(clean, &seed, 1));
            let clip_indent = spelling(group(clean, clip, 4));
            let scaled = spelling(temp);
            let scaled_statement = format!(
                "{uv_name} = (s16) {scaled};{eol}{clip_indent}if ((s16) {scaled} >= 0x100) {{{eol}{clip_indent}{uv_name} = 0xFF;{eol}{clip_indent}}}"
            );
            let edits = [
                (
                    seed_end,
                    seed_end,
                    cs(&format!("{seed_indent}{uv_name} = (s16){raw_name};{eol}")),
                ),
                (raw_uses[2].0, span(clip, 0).1, cs(&scaled_statement)),
                (uv_uses[0].0, uv_uses[0].1, raw.to_vec()),
                (blue_use.0, blue_use.1, cs(&format!("((u16){uv_name})"))),
                (uv_uses[1].0, uv_uses[1].1, raw.to_vec()),
            ];
            if source[start..seed_end] == clean[start..seed_end]
                && edits
                    .iter()
                    .all(|(a, b, _)| source[*a..*b] == clean[*a..*b])
            {
                children.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "stage_projected_blue_in_coordinate.variants" {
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

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef int s32; typedef unsigned short u16;";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(s16 *material, int mode) {
s32 scale;
s32 scaled;
u16 packed;
u16 raw;
scale = *material;
switch (mode) {
case 1:
{
s16 coordinate;
packed = 0x1234;
raw = (packed & 0x1F) * 8;
if (scale != 0x1000) {
do {
scaled = (s32) ((s16) raw * scale) / 4096;
} while (0);
raw = ((s16) scaled >= 0x100) ? 0xFF : (u16) scaled;
}
output->z = 0;
coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;
output->ba = (s16) (alpha + ((s32) (raw << 0x10) >> 8));
*(s16 *)((u8 *)output + 10) = coordinate;
if (mode != 0x60) {
raw = (packed & 0x1F) * 8;
coordinate = M2C_FIELD(texture, u8 *, 5) * 0x10;
output->ba = (s16) (alpha + ((s32) (raw << 0x10) >> 8));
output->t = coordinate;
}
}
break;
default:
break;
}
}
"#;

    fn propose(code: &str) -> Vec<(Text, Text)> {
        variants(&cs(code), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn keeps_the_input_and_stages_the_signed_result_in_the_coordinate() {
        let candidates = propose(SOURCE);
        assert_eq!(candidates.len(), 1);
        let code = spelling(&candidates[0].1);
        assert!(code.contains("coordinate = (s16)raw;"));
        assert!(code.contains("coordinate = (s16) scaled;\nif ((s16) scaled >= 0x100)"));
        assert!(code.contains("raw = M2C_FIELD(texture, u8 *, 5) * 0x10;"));
        assert!(code.contains("(((u16)coordinate) << 0x10)"));
        assert!(code.contains("*(s16 *)((u8 *)output + 10) = raw;"));
        assert!(code.contains("output->t = coordinate;"));
    }

    #[test]
    fn requires_bounded_scale_and_distinct_lifetimes() {
        for (old, new) in [
            ("scale = *material;", "scale = *material;\nscale *= mode;"),
            (
                "if (mode != 0x60) {\nraw =",
                "if (mode != 0x60) {\nif (mode & 1)\nraw =",
            ),
            ("s16 coordinate;", "volatile s16 coordinate;"),
            ("output->z = 0;", "output->z = raw;"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
    #[test]
    fn allows_a_coordinate_shared_by_independent_switch_arms() {
        let source = SOURCE
            .replace("s16 coordinate;\n", "")
            .replace("u16 raw;\n", "u16 raw;\ns16 coordinate;\n")
            .replace(
                "*(s16 *)((u8 *)output + 10) = coordinate;",
                "output->t = coordinate;",
            )
            .replace(
                "default:\nbreak;",
                "case 2:\ncoordinate = 4;\noutput->t = coordinate;\nbreak;\ndefault:\nbreak;",
            );
        let candidates = propose(&source);
        assert_eq!(candidates.len(), 1);
        assert!(spelling(&candidates[0].1).contains("output->t = raw;"));
        assert!(propose(&source.replace("coordinate = 4;\n", "")).is_empty());
        assert!(propose(&source.replace(
            "default:\nbreak;\n}",
            "default:\nbreak;\n}\noutput->s = raw;"
        ))
        .is_empty());
    }
}
