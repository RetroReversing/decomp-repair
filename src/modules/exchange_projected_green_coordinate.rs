//! Exchange a projected green channel and a texture coordinate that fit in either halfword.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::{complex_declarator, declarators};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "exchange_projected_green_coordinate";
const FIELD: &str =
    "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 143,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x7E0) >> 3);") || !contains(source, ") / 4096;") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let arch = cs("mips");
    let field = re_m(r"^#[ \t]*define[ \t]+M2C_FIELD\b[^\r\n]*");
    let fields = field.find_all(&context);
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
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = macros.find_all(&context);
    let control = re(r"\b(?:goto|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    if definitions
        .iter()
        .any(|def| control.search(group(&context, def, 0), 0).is_some())
    {
        return vec![];
    }
    let protected = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        address_taken(part.body(), word)
            || definitions
                .iter()
                .any(|def| token.search(group(&context, def, 0), 0).is_some())
    };
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let green = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \(u16\) \(\(u32\) \({IDENT} & 0x7E0\) >> 3\);\r?\n\1({IDENT}) = \2;\r?\n"
    ));
    let coordinate = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 4\) \* 0x10;\r?$"
    ));
    let mut children = vec![];
    for seed in finditer(&green, clean, part.opening + 1, part.end) {
        let (start, end) = span(&seed, 0);
        let raw = group(clean, &seed, 2);
        let raw_name = spelling(raw);
        let shade = group(clean, &seed, 3);
        let shade_name = spelling(shade);
        let Some(arm) = arm_at(&scopes, start) else {
            continue;
        };
        let Some(ranges) = close(clean, arm.2, '{', '}').and_then(|end| arms(clean, arm.2, end))
        else {
            continue;
        };
        let shade_decl = re_m(&format!(r"^[ \t]*u16[ \t]+({shade_name});\r?$"));
        let declarations = finditer(&shade_decl, clean, arm.0, start);
        let [shade_declaration] = declarations.as_slice() else {
            continue;
        };
        let arm_text = &clean[arm.0..arm.1];
        if protected(raw)
            || protected(shade)
            || raw == shade
            || !declared(&part, raw, start, &header)
                .is_some_and(|(ty, stars)| ty == cs("u16") && stars.is_empty())
            || !declared(&part, shade, start, &header)
                .is_some_and(|(ty, stars)| ty == cs("u16") && stars.is_empty())
            || declarators(arm_text, shade) != [span(shade_declaration, 1).0 - arm.0]
            || complex_declarator(arm_text, shade)
        {
            continue;
        }
        let clamp = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n[ \t]*({id}) = \(s32\) \(\(s16\) {raw} \* ({id})\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n[ \t]*({green}) = \((u16)\) \1;\r?\n",
                r"[ \t]*if \(\(s16\) \1 >= 0x100\) \{{\r?\n[ \t]*({green}) = 0xFF;\r?\n[ \t]*\}}"
            ),
            id = IDENT,
            raw = raw_name,
            green = shade_name
        ));
        let clamps = finditer(&clamp, clean, end, arm.1);
        let [clamp] = clamps.as_slice() else { continue };
        let temp = group(clean, clamp, 1);
        let scale = group(clean, clamp, 2);
        let scale_name = spelling(scale);
        let scale_seed = re_m(&format!(r"^[ \t]*{scale_name} = \*({IDENT});\r?$"));
        let reads = finditer(&scale_seed, clean, part.opening + 1, arm.0);
        let [read] = reads.as_slice() else { continue };
        let alters_scale = re(&format!(
            r"\b{scale_name}\s*(?:(?:[+*/&|^%-]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{scale_name}\b"
        ));
        // The green decode is at most 252. A signed halfword scale keeps the
        // quotient within the signed halfword before either color is packed.
        let raw_write = re(&format!(
            r"\b{raw_name}\s*(?:(?:[+*/&|^%-]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{raw_name}\b"
        ));
        if protected(temp)
            || protected(scale)
            || !declared(&part, raw, span(clamp, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("u16") && stars.is_empty())
            || raw_write.search(&clean[end..span(clamp, 0).0], 0).is_some()
            || !declared(&part, temp, span(clamp, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s32") && stars.is_empty())
            || !declared(&part, scale, span(clamp, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s32") && stars.is_empty())
            || !declared(&part, group(clean, read, 1), span(read, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s16") && stars == cs("*"))
            || alters_scale.find_all(part.body()).len() != 1
            || locals
                .iter()
                .filter(|local| local.name(&part) == scale)
                .count()
                != 1
        {
            continue;
        }
        let pack = re_m(&format!(
            r"^[ \t]*({IDENT})->rg = \(s16\) \(({shade_name}) \+ {IDENT}\);\r?$"
        ));
        let stores = finditer(&pack, clean, span(clamp, 0).1, arm.1);
        let [store] = stores.as_slice() else { continue };
        let pack_use = span(store, 2);
        let shade_refs = [
            span(shade_declaration, 1),
            span(&seed, 3),
            span(clamp, 3),
            span(clamp, 5),
            pack_use,
        ];
        let shade_token = re(&format!(r"\b{shade_name}\b"));
        if finditer(&shade_token, clean, arm.0, arm.1)
            .iter()
            .map(|m| span(m, 0))
            .ne(shade_refs)
        {
            continue;
        }
        let Some(shade_region) = initialized_region(clean, arm, shade_refs[1].0, pack_use.0) else {
            continue;
        };
        let cursor = spelling(group(clean, store, 1));
        for uv_load in finditer(&coordinate, clean, span(clamp, 0).1, pack_use.0) {
            let uv = group(clean, &uv_load, 1);
            let uv_name = spelling(uv);
            let uv_store = re_m(&format!(
                r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\){cursor} \+ 8\) = ({uv_name});\r?$"
            ));
            let writes = finditer(&uv_store, clean, span(&uv_load, 0).1, pack_use.0);
            let [write] = writes.as_slice() else { continue };
            let uv_refs = [span(&uv_load, 1), span(write, 1)];
            let word = re(&format!(r"\b{uv_name}\b"));
            let declarations = re_m(&format!(r"^[ \t]*s16[ \t]+({uv_name});"));
            let Some(local) = locals.iter().find(|d| d.name(&part) == uv) else {
                continue;
            };
            let Some(uv_region) = initialized_region(clean, arm, uv_refs[0].0, uv_refs[1].0) else {
                continue;
            };
            let uses: Vec<_> = finditer(&word, clean, arm.0, arm.1)
                .iter()
                .map(|hit| span(hit, 0))
                .collect();
            let [first, second, later @ ..] = uses.as_slice() else {
                continue;
            };
            if [*first, *second] != uv_refs {
                continue;
            }
            if let Some(&(reload, _)) = later.first() {
                // The overlay can keep using this coordinate if it starts a
                // fresh lifetime after both exchanged base values are dead.
                let after = uv_region.1.max(shade_region.1);
                if reload <= after
                    || !finditer(&coordinate, clean, after, arm.1)
                        .iter()
                        .any(|hit| group(clean, hit, 1) == uv && span(hit, 1).0 == reload)
                {
                    continue;
                }
                let Some((flow, offset)) = arm_flow(arm_text, uv) else {
                    continue;
                };
                if !confines_live_range(&flow, uv, offset + first.0 - arm.0, offset + after - arm.0)
                {
                    continue;
                }
            }
            if protected(uv)
                || local.end > arm.0
                || local.type_(&part) != cs("s16")
                || declarators(part.body(), uv) != [local.name_span.0 - part.opening - 1]
                || complex_declarator(&clean[arm.0..uv_region.1], uv)
                || !independent_arms(&part, &ranges, uv, local.name_span.0, &word, &declarations)
                || !jumps_stay_in_arm(
                    clean,
                    part.opening + 1,
                    part.end,
                    &scopes,
                    &BTreeSet::from([arm]),
                    arm,
                    &[shade_region, uv_region],
                )
            {
                continue;
            }
            let mut edits = Vec::new();
            edits.extend(shade_refs[1..4].iter().map(|&(a, b)| (a, b, uv.to_vec())));
            edits.extend(uv_refs.map(|(a, b)| (a, b, shade.to_vec())));
            let (a, b) = span(clamp, 4);
            edits.push((a, b, cs("s16")));
            edits.push((pack_use.0, pack_use.1, cs(&format!("((u16){uv_name})"))));
            if edits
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
    if method != "exchange_projected_green_coordinate.variants" {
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

    const HEADER: &str = "typedef signed char s8; typedef unsigned char u8; typedef short s16; typedef int s32; typedef unsigned short u16; typedef unsigned int u32;";
    const SOURCE: &str = r#"#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))
void f(s16 *input, int mode) {
s16 coordinate;
s32 scale;
s32 computed;
u16 packed;
u16 raw;
scale = *input;
switch (mode) {
case 1:
{
u16 green;
packed = 0x1234;
raw = (u16) ((u32) (packed & 0x7E0) >> 3);
green = raw;
if (scale != 0x1000) {
do {
computed = (s32) ((s16) raw * scale) / 4096;
} while (0);
green = (u16) computed;
if ((s16) computed >= 0x100) {
green = 0xFF;
}
}
output->z = 0;
coordinate = M2C_FIELD(texture, u8 *, 4) * 0x10;
*(s16 *)((u8 *)output + 8) = coordinate;
output->rg = (s16) (green + highColor);
}
break;
case 2:
coordinate = 23;
output->s = coordinate;
break;
}
}
"#;

    fn propose(code: &str) -> Vec<(Text, Text)> {
        variants(&cs(code), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn exchanges_overlapping_bounded_lifetimes() {
        let result = propose(SOURCE);
        assert_eq!(result.len(), 1);
        let source = spelling(&result[0].1);
        assert!(source.contains("coordinate = raw;"));
        assert!(source.contains("coordinate = (s16) computed;"));
        assert!(source.contains("green = M2C_FIELD(texture, u8 *, 4) * 0x10;"));
        assert!(source.contains("*(s16 *)((u8 *)output + 8) = green;"));
        assert!(source.contains("output->rg = (s16) (((u16)coordinate) + highColor);"));
    }

    #[test]
    fn rejects_ambiguous_binding_and_unbounded_inputs() {
        for (old, new) in [
            ("scale = *input;", "scale = *input;\nscale <<= 2;"),
            ("green = raw;", "green = raw;\nraw = 0x7FFF;"),
            ("coordinate = 23;\n", ""),
            ("u16 green;", "volatile u16 green;"),
            ("+ 8) = coordinate", "+ 10) = coordinate"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
    #[test]
    fn exchanges_base_coordinate_with_a_fresh_overlay_decode() {
        let source = SOURCE.replace("u16 green;\n","{\nu16 green;\n").replace(
            "output->rg = (s16) (green + highColor);",
            "output->rg = (s16) (green + highColor);\n}\nif (mode != 0x60) {\ncoordinate = M2C_FIELD(texture, u8 *, 4) * 0x10;\noutput->t = coordinate;\n}",
        );
        let found = propose(&source);
        assert_eq!(found.len(), 1);
        let rewritten = spelling(&found[0].1);
        assert!(rewritten.contains("green = M2C_FIELD(texture, u8 *, 4) * 0x10;"));
        assert!(rewritten
            .contains("coordinate = M2C_FIELD(texture, u8 *, 4) * 0x10;\noutput->t = coordinate;"));
        assert!(propose(&source.replace(
            "if (mode != 0x60) {\ncoordinate =",
            "if (mode != 0x60) {\nif (mode & 1)\ncoordinate =",
        ))
        .is_empty());
    }
}
