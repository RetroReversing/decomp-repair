//! Outline a fixed-point shade clamp when its signed result is immediately overwritten.
use super::c_scan::enclosing_block;
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, locals_for, view, Decl, View, IDENT};
use super::loop_storage_shapes::fresh;
use super::pattern_repairs::{close, contains, finditer, group, re_m, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

const FAMILY: &str = "outline_scaled_halfword_clamp";
type Text = Vec<char>;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 134,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn spell(value: &[char]) -> String {
    value.iter().collect()
}

fn visible(part: &View, decl: &Decl, before: usize) -> bool {
    if decl.end > before {
        return false;
    }
    enclosing_block(&part.clean, decl.start as isize, part.opening as isize)
        .filter(|&opening| opening >= 0)
        .and_then(|opening| close(&part.clean, opening as usize, '{', '}'))
        .is_some_and(|end| before < end)
}

pub(super) fn definition(name: &str, newline: &str) -> String {
    format!(
        concat!(
            "static __inline__ u16 {name}(s16 component, s32 scale) {{\n",
            "    s32 scaled = (s32)(component * scale) / 4096;\n",
            "    if (scaled >= 0x100) {{\n",
            "        scaled = 0xFF;\n",
            "    }}\n",
            "    return (u16)scaled;\n",
            "}}\n",
        ),
        name = name,
    )
    .replace('\n', newline)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "/ 4096") || !contains(source, ">= 0x100") && !contains(source, ">= 256") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let Some((function_start, _)) = super::csource::find(source, name) else {
        return vec![];
    };
    let pattern = re_m(&format!(
        concat!(
            r"^(([ \t]*)({id}) = \(s32\) \(\(s16\) ({id}) \* ({id})\) / 4096;[ \t]*\r?\n",
            r"[ \t]*if \(\3 >= (?:0x100|256)\) \{{[ \t]*\r?\n",
            r"[ \t]*\3 = (?:0xFF|255);[ \t]*\r?\n[ \t]*\}}[ \t]*\r?\n",
            r"[ \t]*\4 = \(u16\) \3;[ \t]*\r?\n)",
            r"[ \t]*\3 = \(s32\) \(\(s16\) ({id}) \* ({id})\) / 4096;[ \t]*\r?\n",
        ),
        id = IDENT,
    ));
    let sites = finditer(&pattern, &part.clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }

    let clean_header = super::csource::blank(header);
    let context = [&clean_header[..], &['\n'], &part.clean[..part.opening]].concat();
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("u16", 16, false), ("s32", 32, true)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context)
        .iter()
        .map(|hit| spell(group(&context, hit, 1)))
        .collect();
    if [
        "static",
        "__inline__",
        "s16",
        "u16",
        "s32",
        "component",
        "scale",
        "scaled",
    ]
    .iter()
    .any(|name| macros.contains(*name))
    {
        return vec![];
    }

    let locals = locals_for(&part);
    let helper_name = spell(&fresh(source, &context, &cs("scaleProjectedShadeHalfword")));
    let mut proposals = Vec::new();
    for hit in sites {
        let (start, end) = span(&hit, 1);
        let (_, run_end) = span(&hit, 0);
        if source[start..run_end] != part.clean[start..run_end] {
            continue;
        }
        let temp = group(&part.clean, &hit, 3);
        let shade = group(&part.clean, &hit, 4);
        let scale = group(&part.clean, &hit, 5);
        let next_shade = group(&part.clean, &hit, 6);
        let next_scale = group(&part.clean, &hit, 7);
        // This adjacent assignment kills the intermediate before any later use.
        if [shade, scale, next_shade, next_scale].contains(&temp)
            || [temp, shade, scale, next_shade, next_scale]
                .iter()
                .any(|value| macros.contains(&spell(value)))
            || [(temp, "s32"), (shade, "u16"), (scale, "s32")]
                .iter()
                .any(|(value, ty)| {
                    !locals.iter().any(|decl| {
                        decl.name(&part) == *value
                            && decl.type_(&part) == cs(ty)
                            && visible(&part, decl, start)
                    })
                })
        {
            continue;
        }
        let indent = spell(group(&part.clean, &hit, 2));
        let newline = if source[end - 2] == '\r' {
            "\r\n"
        } else {
            "\n"
        };
        let shade = spell(shade);
        let scale = spell(scale);
        let call = format!("{indent}{shade} = {helper_name}((s16){shade}, {scale});{newline}");
        let edits = [
            (
                function_start,
                function_start,
                cs(&definition(&helper_name, newline)),
            ),
            (start, end, cs(&call)),
        ];
        proposals.push((cs(FAMILY), edit(source, &edits)));
        if proposals.len() == 8 {
            break;
        }
    }
    proposals
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if method != "outline_scaled_halfword_clamp.variants" {
        return None;
    }
    let [source, name, header] = args else {
        return None;
    };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, candidate)| tuple(&[s(family), s(candidate)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef short s16;\ntypedef unsigned short u16;\ntypedef int s32;\n";
    const BODY: &str = concat!(
        "u16 draw(void) {\nu16 shade;\nu16 next;\ns32 scaleFactor;\ns32 word;\n",
        "shade = 123;\nnext = 56;\nscaleFactor = 8192;\n",
        "word = (s32) ((s16) shade * scaleFactor) / 4096;\n",
        "if (word >= 0x100) {\nword = 0xFF;\n}\nshade = (u16) word;\n",
        "word = (s32) ((s16) next * scaleFactor) / 4096;\n",
        "return shade + (u16) word;\n}\n",
    );

    #[test]
    fn outlines_one_scale_and_clamp_and_keeps_the_overwrite() {
        let children = variants(&cs(BODY), &cs("draw"), &cs(HEADER));
        assert_eq!(children.len(), 1);
        let expected = definition("scaleProjectedShadeHalfword", "\n")
            + &BODY.replace(
                concat!(
                    "word = (s32) ((s16) shade * scaleFactor) / 4096;\n",
                    "if (word >= 0x100) {\nword = 0xFF;\n}\nshade = (u16) word;\n",
                ),
                "shade = scaleProjectedShadeHalfword((s16)shade, scaleFactor);\n",
            );
        assert_eq!(spell(&children[0].1), expected);
    }

    #[test]
    fn leaves_observable_values_and_live_results_alone() {
        for changed in [
            BODY.replace("u16 shade;", "volatile u16 shade;"),
            BODY.replace("s32 scaleFactor;", "short scaleFactor;"),
            BODY.replace("shade = 123;", "retain(&word);\nshade = 123;"),
            BODY.replace("((s16) next * scaleFactor)", "((s16) next * word)"),
            BODY.replace(
                "shade = (u16) word;\n",
                "shade = (u16) word;\nobserve(word);\n",
            ),
            BODY.replace("shade = (u16) word;\n", "shade = (u16) word;\nresume:\n"),
        ] {
            assert!(variants(&cs(&changed), &cs("draw"), &cs(HEADER)).is_empty());
        }
    }
}
