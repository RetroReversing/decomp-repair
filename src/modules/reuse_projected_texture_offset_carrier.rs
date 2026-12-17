//! Reuse the first projected coordinate across disjoint draw arms.
use super::case_temporary_repairs::{depth_at, switches};
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span, Edit};
use super::reorder_vertex_texture_halfwords::normalizers;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Span = (usize, usize);
const FAMILY: &str = "reuse_projected_texture_offset_carrier";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 117,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

struct VertexS {
    arm: Span,
    capture: Span,
    read: Span,
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "u8 *, 0) * 0x10;") || !contains(source, " + 8) = ") {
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
    let macro_lines = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&macro_lines, &context, 0, context.len());
    let field_reader = re_m(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+M2C_FIELD\b[^\r\n]*");
    let reader = finditer(&field_reader, &context, 0, context.len());
    let [reader] = reader.as_slice() else {
        return vec![];
    };
    let expected_reader =
        cs("#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))");
    if group(&context, reader, 0) != expected_reader
        || contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*(?:include\b|(?:define|undef)[ \t]+(?:s8|s16|u8|u32)\b)")
            .search(&context, 0)
            .is_some()
        || re_m(r"^[ \t]*#|\b(?:typedef|asm|__asm__|setjmp|longjmp)\b|\bgoto\s*\*")
            .search(part.body(), 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s8|s16|u8|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [
            ("s8", 8, true),
            ("s16", 16, true),
            ("u8", 8, false),
            ("u32", 32, false),
        ]
        .into_iter()
        .any(|(ty, bits, signed)| {
            scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
        })
    {
        return vec![];
    }
    let macro_control = re(r"\b(?:goto|break|continue|return|case|setjmp|longjmp)\b");
    if macros
        .iter()
        .any(|m| macro_control.search(group(&context, m, 0), 0).is_some())
    {
        return vec![];
    }
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let names: BTreeSet<Text> = finditer(&macro_names, &context, 0, context.len())
        .iter()
        .map(|m| group(&context, m, 1).to_vec())
        .collect();
    let narrow = normalizers(&context, &names);
    if narrow.is_empty() {
        return vec![];
    }

    let capture = re_m(&format!(
        r"^[ \t]*({IDENT}) = M2C_FIELD\(({IDENT}), u8 \*, 0\) \* 0x10;\r?$"
    ));
    let to_member = re_m(&format!(
        r"^[ \t]*({IDENT})->s = ({IDENT})\(({IDENT})\);\r?$"
    ));
    let to_offset = re_m(&format!(
        r"^[ \t]*\*\(s16 \*\)\(\(u8 \*\)({IDENT}) \+ 8\) = ({IDENT});\r?$"
    ));
    let spell = |text: &[char]| text.iter().collect::<String>();
    let word = |binding: &[char]| re(&format!(r"\b{}\b", spell(binding)));
    let hidden = |binding: &[char]| {
        let pattern = word(binding);
        macros
            .iter()
            .any(|m| pattern.search(group(&context, m, 0), 0).is_some())
    };
    let declaration = |ty: &str, binding: &[char], before: usize| {
        let name = spell(binding);
        let decl = re_m(&format!(r"^[ \t]*{ty}[ \t]+({name});[ \t]*\r?$"));
        let bindings = re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
        ));
        let [head] = &finditer(&decl, clean, part.opening + 1, before)[..] else {
            return None;
        };
        let from = span(head, 0).0;
        if depth_at(clean, part.opening + 1, from) != 0
            || finditer(&bindings, clean, part.opening + 1, part.end).len() != 1
            || address_taken(part.body(), binding)
            || hidden(binding)
        {
            return None;
        }
        Some((span(head, 1).0, bindings))
    };

    let mut result = Vec::new();
    for (switch, end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, end) else {
            continue;
        };
        let mut normalized: BTreeMap<(Text, Text, Text), Vec<VertexS>> = BTreeMap::new();
        let mut offsets = BTreeSet::new();
        for &(start, stop) in &ranges {
            for hit in finditer(&capture, clean, start, stop) {
                let binding = group(clean, &hit, 1);
                let scratch = group(clean, &hit, 2);
                let cap = span(&hit, 1);
                let (from, until) = span(&hit, 0);
                for (expression, read_group, ty) in [(&to_member, 3, "s16"), (&to_offset, 2, "u32")]
                {
                    let Some((outer, binding_re)) = declaration(ty, binding, switch) else {
                        continue;
                    };
                    let mention = word(binding);
                    let Some((flow, flow_start)) = arm_flow(&clean[start..stop], binding) else {
                        continue;
                    };
                    for store in finditer(expression, clean, until, stop) {
                        let value = group(clean, &store, read_group);
                        let cursor = group(clean, &store, 1);
                        let read = span(&store, read_group);
                        let (out_from, out_end) = span(&store, 0);
                        if value != binding
                            || names.contains(cursor)
                            || names.contains(scratch)
                            || (read_group == 3 && !narrow.contains(group(clean, &store, 2)))
                            || source[from..until] != clean[from..until]
                            || source[out_from..out_end] != clean[out_from..out_end]
                            || finditer(&mention, clean, from, out_end).len() != 2
                            || !confines_live_range(
                                &flow,
                                binding,
                                flow_start + from - start,
                                flow_start + out_end - start,
                            )
                            || !independent_arms(
                                &part,
                                &ranges,
                                binding,
                                outer,
                                &mention,
                                &binding_re,
                            )
                        {
                            continue;
                        }
                        if read_group == 3 {
                            normalized
                                .entry((scratch.to_vec(), cursor.to_vec(), binding.to_vec()))
                                .or_default()
                                .push(VertexS {
                                    arm: (start, stop),
                                    capture: cap,
                                    read,
                                });
                        } else {
                            offsets.insert((scratch.to_vec(), cursor.to_vec(), binding.to_vec()));
                        }
                    }
                }
            }
        }
        for ((scratch, cursor, binding), sites) in &normalized {
            if sites.len() < 2
                || sites
                    .iter()
                    .map(|site| site.arm)
                    .collect::<BTreeSet<_>>()
                    .len()
                    != sites.len()
            {
                continue;
            }
            for (raw, destination, donor) in &offsets {
                if raw != scratch || destination != cursor || donor == binding {
                    continue;
                }
                let donor_mentions = word(donor);
                if sites.iter().any(|site| {
                    donor_mentions
                        .search(&clean[site.arm.0..site.arm.1], 0)
                        .is_some()
                }) {
                    continue;
                }
                let edits: Vec<Edit> = sites
                    .iter()
                    .flat_map(|site| {
                        [
                            (site.capture.0, site.capture.1, donor.clone()),
                            (site.read.0, site.read.1, donor.clone()),
                        ]
                    })
                    .collect();
                result.push((cs(FAMILY), edit(source, &edits)));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_projected_texture_offset_carrier.variants" {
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

    const HEADER: &str = concat!(
        "typedef signed char s8; typedef unsigned char u8;\n",
        "typedef signed short s16; typedef unsigned short u16;\n",
        "typedef signed int s32; typedef unsigned int u32;\n",
    );
    const SOURCE: &str = concat!(
        "#define M2C_FIELD(expr, type_ptr, offset) (*(type_ptr)((s8 *)(expr) + (offset)))\n",
        "static __inline__ s16 narrow(s32 value) { return (s16)(u16)value; }\n",
        "void draw(s32 mode) {\ns16 original;\nu32 shared;\n",
        "switch (mode) {\ncase 4:\n{\n",
        "original = M2C_FIELD(temp, u8 *, 0) * 0x10;\n",
        "if (need_packet) {\nmake_packet();\n}\n",
        "out->s = narrow(original);\n",
        "}\nbreak;\ncase 8:\n{\n",
        "original = M2C_FIELD(temp, u8 *, 0) * 0x10;\n",
        "out->s = narrow(original);\n",
        "}\nbreak;\ncase 9:\n{\n",
        "shared = M2C_FIELD(temp, u8 *, 0) * 0x10;\n",
        "*(s16 *)((u8 *)out + 8) = shared;\n",
        "}\nbreak;\n}\n}\n"
    );
    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .map(|(_, code)| code.into_iter().collect())
            .collect()
    }

    #[test]
    fn reuses_the_same_coordinate_across_both_normalized_draws() {
        let expected = SOURCE
            .replace("original = M2C_FIELD", "shared = M2C_FIELD")
            .replace("narrow(original)", "narrow(shared)");
        assert_eq!(children(SOURCE, HEADER), [expected]);
    }

    #[test]
    fn rejects_live_escaping_or_unbounded_carriers() {
        for code in [
            SOURCE.replace("u32 shared;", "volatile u32 shared;"),
            SOURCE.replace("narrow(original);", "narrow(original);\nconsume(shared);"),
            SOURCE.replace("make_packet();", "make_packet(&original);"),
            SOURCE.replace("= shared;\n", "= shared;\nconsume(&shared);"),
            SOURCE.replace("u8 *, 0) * 0x10", "u8 *, 0) * 0x1000"),
            SOURCE.replace("return (s16)(u16)value;", "return transform(value);"),
            SOURCE
                .replace("case 8:\n{\n", "case 8:\n{\nif (skip) goto store_it;\n")
                .replacen(
                    "out->s = narrow(original);\n}\nbreak;\ncase 9:",
                    "store_it:\nout->s = narrow(original);\n}\nbreak;\ncase 9:",
                    1,
                ),
        ] {
            assert!(children(&code, HEADER).is_empty(), "{code}");
        }
        assert!(children(SOURCE, &format!("{HEADER}#define shared next_texture()\n")).is_empty());
    }
}
