//! Reuse a projected overlay coordinate for the preceding base red channel.
use std::collections::BTreeSet;

use super::case_temporary_repairs::switches;
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, locals_for, view, IDENT};
use super::loaded_byte_repairs::declarators;
use super::narrow_projected_base_shade::independent_arms;
use super::narrow_store_repairs::declared;
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::reuse_disjoint_color_scalar::{
    arm_at, initialized_region, jumps_stay_in_arm, switch_arms,
};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reuse_projected_red_coordinate";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 142,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spelling(word: &[char]) -> String {
    word.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0xF800) >> 8;") || !contains(source, ") / 4096;") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&clean[..part.opening], &['\n'], &header].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include|undef)\b")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b").search(part.body(), 0).is_some()
        || [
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
                || scalar(&cs(kind), &context, Some(&arch), &[]) != Some(width)
        })
    {
        return vec![];
    }
    let macros = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\\r?\n)*");
    let definitions = macros.find_all(&context);
    let protected = |word: &[char]| {
        let token = re(&format!(r"\b{}\b", spelling(word)));
        address_taken(part.body(), word)
            || definitions
                .iter()
                .any(|def| token.search(group(&context, def, 0), 0).is_some())
    };
    let type_macro = re_m(r"^[ \t]*#[ \t]*define[ \t]+(?:u16|s16|s32|u32)\b");
    if type_macro.search(&context, 0).is_some()
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else {
        return vec![];
    };
    let locals = locals_for(&part);
    let red = re_m(&format!(
        r"^([ \t]*)({IDENT}) = \(u32\) \(({IDENT}) & 0xF800\) >> 8;\r?\n\1({IDENT}) = \(u16\) \2;\r?\n"
    ));
    let overlay_coord = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\({IDENT}, u8 \*, 3\) \* 0x10;\r?$"
    ));
    let overlay = re_m(&format!(r"^[ \t]*if \(({IDENT}) != 0x60\) \{{\r?$"));

    let mut result = vec![];
    for seed in finditer(&red, clean, part.opening + 1, part.end) {
        let (start, seed_end) = span(&seed, 0);
        let old = group(clean, &seed, 4);
        let old_name = spelling(old);

        let Some(scope) = arm_at(&scopes, start) else {
            continue;
        };
        let Some(close_switch) = close(clean, scope.2, '{', '}') else {
            continue;
        };
        if !switches(clean, part.opening, part.end).contains(&(scope.2, close_switch)) {
            continue;
        }
        let Some(ranges) = arms(clean, scope.2, close_switch) else {
            continue;
        };

        let old_decl = re_m(&format!(r"^[ \t]*u16[ \t]+({old_name});\r?\n"));
        let declarations = finditer(&old_decl, clean, scope.0, start);
        let [declaration] = declarations.as_slice() else {
            continue;
        };
        let declaration = span(declaration, 0);
        let old_token = re(&format!(r"\b{old_name}\b"));
        if protected(old)
            || !declared(&part, old, start, &header)
                .is_some_and(|(ty, stars)| ty == cs("u16") && stars.is_empty())
            || declarators(part.body(), old).len() != 1
        {
            continue;
        }

        let clamp = re_m(&format!(
            concat!(
                r"^[ \t]*do \{{\r?\n",
                r"[ \t]*({id}) = \(s32\) \(\(s16\) ({red}) \* ({id})\) / 4096;\r?\n",
                r"[ \t]*\}} while \(0\);\r?\n",
                r"[ \t]*({red}) = \((u16)\) \1;\r?\n",
                r"[ \t]*if \(\1 >= 0x100\) \{{\r?\n",
                r"[ \t]*({red}) = 0xFF;\r?\n[ \t]*\}}"
            ),
            id = IDENT,
            red = old_name
        ));
        let clamps = finditer(&clamp, clean, seed_end, scope.1);
        let [clamp] = clamps.as_slice() else { continue };
        let decoded = group(clean, &seed, 2);
        let scaled = group(clean, clamp, 1);
        if protected(decoded)
            || protected(scaled)
            || !declared(&part, decoded, start, &header)
                .is_some_and(|(ty, stars)| ty == cs("u32") && stars.is_empty())
            || !declared(&part, scaled, span(clamp, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s32") && stars.is_empty())
        {
            continue;
        }

        // RGB565 red is at most 248. A signed halfword scale keeps the
        // quotient in range even before the upper clamp.
        let scale = group(clean, clamp, 3);
        let scale_name = spelling(scale);
        let scale_seed = re_m(&format!(r"^[ \t]*{scale_name} = \*({IDENT});\r?$"));
        let reads = finditer(&scale_seed, clean, part.opening + 1, scope.0);
        let [read] = reads.as_slice() else { continue };
        let pointer = group(clean, read, 1);
        let altered = re(&format!(
            r"\b{scale_name}\s*(?:(?:[+*/&|^%-]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{scale_name}\b"
        ));
        let written = altered.find_all(part.body());
        if protected(scale)
            || written.len() != 1
            || !declared(&part, scale, start, &header)
                .is_some_and(|(ty, stars)| ty == cs("s32") && stars.is_empty())
            || !declared(&part, pointer, span(read, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s16") && stars == cs("*"))
            || locals
                .iter()
                .filter(|local| local.name(&part) == scale)
                .count()
                != 1
            || !declared(&part, scale, span(clamp, 0).0, &header)
                .is_some_and(|(ty, stars)| ty == cs("s32") && stars.is_empty())
        {
            continue;
        }

        let publish = re_m(&format!(
            r"^[ \t]*{IDENT}->rg = \(s16\) \({IDENT} \+ \(\(s32\) \(({old_name}) << 0x10\) >> 8\)\);\r?$"
        ));
        let stores = finditer(&publish, clean, span(clamp, 0).1, scope.1);
        let [store] = stores.as_slice() else { continue };
        let publish_at = span(store, 1);
        let old_uses: Vec<_> = finditer(&old_token, clean, part.opening + 1, part.end)
            .iter()
            .map(|hit| span(hit, 0))
            .collect();
        if old_uses.len() != 6
            || old_uses[1..]
                != [
                    span(&seed, 4),
                    span(clamp, 2),
                    span(clamp, 4),
                    span(clamp, 6),
                    publish_at,
                ]
        {
            continue;
        }

        let Some(live) = initialized_region(clean, scope, span(&seed, 4).0, publish_at.0) else {
            continue;
        };
        let gates = finditer(&overlay, clean, publish_at.1, scope.1);
        let Some(next) = gates.first() else { continue };
        let next_at = span(next, 0).1;
        if live.1 >= next_at {
            continue;
        }

        for coord in finditer(&overlay_coord, clean, next_at, scope.1) {
            let carrier = group(clean, &coord, 1);
            let carrier_name = spelling(carrier);
            let word = re(&format!(r"\b{carrier_name}\b"));
            let decls = re_m(&format!(r"^[ \t]*s16[ \t]+({carrier_name});"));
            let Some(local) = locals.iter().find(|d| d.name(&part) == carrier) else {
                continue;
            };
            if local.end > scope.0
                || local.type_(&part) != cs("s16")
                || protected(carrier)
                || declarators(part.body(), carrier) != [local.name_span.0 - part.opening - 1]
                || word.search(&clean[scope.0..span(&coord, 1).0], 0).is_some()
                || !independent_arms(&part, &ranges, carrier, local.name_span.0, &word, &decls)
                || !jumps_stay_in_arm(
                    clean,
                    part.opening + 1,
                    part.end,
                    &scopes,
                    &BTreeSet::from([scope]),
                    scope,
                    &[live],
                )
            {
                continue;
            }

            let mut changes = vec![(declaration.0, declaration.1, vec![])];
            for (a, b) in old_uses[1..5].iter().copied() {
                changes.push((a, b, carrier.to_vec()));
            }
            for (a, b) in [(span(&seed, 4).1 + 4, span(&seed, 4).1 + 7), span(clamp, 5)] {
                if clean[a..b] != cs("u16") {
                    changes.clear();
                    break;
                }
                changes.push((a, b, cs("s16")));
            }
            if changes.is_empty()
                || changes
                    .iter()
                    .any(|(a, b, _)| source[*a..*b] != clean[*a..*b])
            {
                continue;
            }
            // Preserve the unsigned halfword interpretation at the pack.
            changes.push((
                publish_at.0,
                publish_at.1,
                cs(&format!("((u16){carrier_name})")),
            ));

            result.push((cs(FAMILY), edit(source, &changes)));
        }
    }
    result
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "reuse_projected_red_coordinate.variants" {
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
        "typedef short s16; typedef int s32; typedef unsigned short u16; typedef unsigned int u32;";
    const SOURCE: &str = r#"void f(s16 *input, int mode) {
s16 coord;
s32 scale;
u16 packed;
u16 green;
u32 decoded;
s32 scaled;
scale = *input;
switch (mode) {
case 1:
{
{
u16 red;
packed = 31;
green = 0;
decoded = (u32) (packed & 0xF800) >> 8;
red = (u16) decoded;
if (scale != 0x1000) {
do {
scaled = (s32) ((s16) red * scale) / 4096;
} while (0);
red = (u16) scaled;
if (scaled >= 0x100) {
red = 0xFF;
}
}
output->rg = (s16) (green + ((s32) (red << 0x10) >> 8));
}
if (mode != 0x60) {
coord = M2C_FIELD(tex, u8 *, 3) * 0x10;
output->t = coord;
}
}
break;
case 2:
coord = 3;
output->t = coord;
break;
}
}
"#;

    fn propose(src: &str) -> Vec<(Text, Text)> {
        variants(&cs(src), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn reuses_coordinate_after_proving_signed_scale_and_preserves_packed_bits() {
        let found = propose(SOURCE);
        assert_eq!(found.len(), 1);
        let text = spelling(&found[0].1);
        assert!(!text.contains("u16 red;"));
        assert!(text.contains("coord = (s16) decoded;"));
        assert!(text.contains("coord = (s16) scaled;"));
        assert!(text.contains("(((u16)coord) << 0x10)"));
        assert!(text.contains("coord = M2C_FIELD(tex, u8 *, 3) * 0x10;"));
    }

    #[test]
    fn leaves_live_coordinates_and_unbounded_scales_alone() {
        for (old, new) in [
            ("scale = *input;", "scale = *input;\nscale += mode;"),
            ("green = 0;", "green = 0;\ncoord = 3;"),
            ("coord = 3;\noutput->t", "output->t"),
            ("u16 red;", "volatile u16 red;"),
            ("if (scale != 0x1000)", "if (coord != 0x1000)"),
        ] {
            assert!(propose(&SOURCE.replace(old, new)).is_empty(), "{old}");
        }
    }
}
