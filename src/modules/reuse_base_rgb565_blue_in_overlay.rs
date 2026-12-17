//! Reuse a finished base draw's blue halfword for the same overlay channel.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reuse_base_rgb565_blue_in_overlay";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 116,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    use super::case_temporary_repairs::{depth_at, switches};
    use super::narrow_projected_base_shade::{arm_flow, confines_live_range, independent_arms};
    use super::paired_case_shade_lifetimes::arms;

    if !contains(source, " & 0x1F) * 8;") || !contains(source, " >>= 8;") {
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
    if contains(&context, "##")
        || re_m(r"^[ \t]*#").search(part.body(), 0).is_some()
        || re_m(r"^[ \t]*#[ \t]*(?:include\b|(?:define|undef)[ \t]+(?:s16|s32|u32)\b)")
            .search(&context, 0)
            .is_some()
        || re(r"\btypedef\b[^;{}]*\bvolatile\b[^;{}]*\b(?:s16|s32|u32)\s*;")
            .search(&context, 0)
            .is_some()
        || [("s16", 16, true), ("s32", 32, true), ("u32", 32, false)]
            .into_iter()
            .any(|(ty, bits, signed)| {
                scalar(&cs(ty), &context, Some(&cs("mips")), &[]) != Some((bits, signed))
            })
    {
        return vec![];
    }
    let overlay = re_m(&format!(r"^[ \t]*if \({IDENT} != 0x60\) (\{{)"));
    let base_pack = re_m(&format!(
        concat!(
            r"^[ \t]*s32 ({id}) = \(\(s32\) \(({id}) << 0x10\) >> 8\);\r?\n",
            r"[ \t]*{id}->ba = \(s16\) \(\({id} & 0xFF\) \+ \1\);"
        ),
        id = IDENT
    ));
    let capture = re_m(&format!(r"^[ \t]*({IDENT}) = \({IDENT} & 0x1F\) \* 8;\r?$"));
    let pack = re_m(&format!(
        concat!(
            r"^[ \t]*s32 ({id}) = \(s32\) \(\(u32\) ({id}) << 0x10\);\r?\n",
            r"[ \t]*\1 >>= 8;\r?\n",
            r"[ \t]*{id}->ba = \(s16\) \(\(\(u32\) \({id} & 0xFF\)\) \+ \1\);"
        ),
        id = IDENT
    ));
    let declaration = |name: &str| re_m(&format!(r"^[ \t]*s16[ \t]+{name};[ \t]*\r?\n"));
    let bindings = |name: &str| {
        re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{name}\b[ \t]*(?=[,;=)\[])"
        ))
    };
    let directives = re_m(r"^[ \t]*#[ \t]*(?:define|undef)\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let macros = finditer(&directives, &context, 0, context.len());
    let macro_control = re(r"\b(?:goto|break|continue|return|case|setjmp|longjmp)\b");
    if macros
        .iter()
        .any(|hit| macro_control.search(group(&context, hit, 0), 0).is_some())
        || re(r"\b(?:typedef|asm|__asm__|setjmp|longjmp)\b|\bgoto\s*\*")
            .search(part.body(), 0)
            .is_some()
    {
        return vec![];
    }

    let mut proposals = Vec::new();
    for (switch, switch_end) in switches(clean, part.opening, part.end) {
        let Some(ranges) = arms(clean, switch, switch_end) else {
            continue;
        };
        for &(start, end) in &ranges {
            for gate in finditer(&overlay, clean, start, end) {
                let opening = span(&gate, 1).0;
                let Some(stop) = close(clean, opening, '{', '}') else {
                    continue;
                };
                let Some(donor) = finditer(&base_pack, clean, start, span(&gate, 0).0)
                    .last()
                    .map(|hit| group(clean, hit, 2))
                else {
                    continue;
                };
                let donor_name: String = donor.iter().collect();
                let donor_word = re(&format!(r"\b{donor_name}\b"));
                let donor_bindings = bindings(&donor_name);
                let [donor_decl] =
                    &finditer(&declaration(&donor_name), clean, part.opening + 1, switch)[..]
                else {
                    continue;
                };
                let donor_at = span(donor_decl, 0).0;
                let donor_token = finditer(&donor_word, clean, donor_at, span(donor_decl, 0).1);
                let [donor_token] = donor_token.as_slice() else {
                    continue;
                };
                if stop > end
                    || depth_at(clean, part.opening + 1, donor_at) != 0
                    || donor_word.search(&clean[opening..stop], 0).is_some()
                    || donor_bindings.search(&clean[start..end], 0).is_some()
                    || address_taken(part.body(), donor)
                    || macros
                        .iter()
                        .any(|hit| donor_word.search(group(&context, hit, 0), 0).is_some())
                {
                    continue;
                }

                for write in finditer(&pack, clean, opening + 1, stop) {
                    let local = group(clean, &write, 2);
                    let local_name: String = local.iter().collect();
                    let word = re(&format!(r"\b{local_name}\b"));
                    let [decl] = &finditer(
                        &declaration(&local_name),
                        clean,
                        opening + 1,
                        span(&write, 0).0,
                    )[..] else {
                        continue;
                    };
                    let [first, capture_ref, pack_ref] =
                        &finditer(&word, clean, part.opening + 1, part.end)[..]
                    else {
                        continue;
                    };
                    let (decl_at, decl_end) = span(decl, 0);
                    let (capture_at, capture_end) = span(capture_ref, 0);
                    if !(decl_at <= span(first, 0).0 && span(first, 0).1 <= decl_end)
                        || span(pack_ref, 0) != span(&write, 2)
                        || depth_at(clean, opening + 1, decl_at) != 0
                        || depth_at(clean, opening + 1, capture_at) != 0
                        || !finditer(&capture, clean, decl_end, span(&write, 0).0)
                            .iter()
                            .any(|hit| span(hit, 1) == (capture_at, capture_end))
                        || macros
                            .iter()
                            .any(|hit| word.search(group(&context, hit, 0), 0).is_some())
                        || source[decl_at..decl_end] != clean[decl_at..decl_end]
                    {
                        continue;
                    }
                    // The old color cannot be observed between the overlay's entry
                    // and exit. Reject jumps into the replacement lifetime.
                    if !independent_arms(
                        &part,
                        &ranges,
                        donor,
                        span(donor_token, 0).0,
                        &donor_word,
                        &donor_bindings,
                    ) {
                        continue;
                    }
                    let Some((flow, offset)) = arm_flow(&clean[start..end], donor) else {
                        continue;
                    };
                    if !confines_live_range(
                        &flow,
                        donor,
                        offset + opening - start,
                        offset + stop - start,
                    ) {
                        continue;
                    }
                    let (read_at, read_end) = span(&write, 2);
                    proposals.push((
                        cs(FAMILY),
                        edit(
                            source,
                            &[
                                (decl_at, decl_end, vec![]),
                                (capture_at, capture_end, donor.to_vec()),
                                (read_at, read_end, donor.to_vec()),
                            ],
                        ),
                    ));
                }
            }
        }
    }
    proposals
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reuse_base_rgb565_blue_in_overlay.variants" {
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

    const HEADER: &str =
        "typedef signed short s16; typedef signed int s32; typedef unsigned int u32;";
    const SAMPLE: &str = concat!(
        "void draw(s32 mode, u32 word, u32 alpha) {\n",
        "s16 baseBlue;\n",
        "switch (mode) {\ncase 1:\n{\n",
        "baseBlue = (word & 0x1F) * 8;\n",
        "{\ns32 high = ((s32) (baseBlue << 0x10) >> 8);\n",
        "out->ba = (s16) ((alpha & 0xFF) + high);\n}\n",
        "if (mode != 0x60) {\ns16 overlayBlue;\n",
        "overlayBlue = (word & 0x1F) * 8;\n",
        "{\ns32 high = (s32) ((u32) overlayBlue << 0x10);\n",
        "high >>= 8;\nout->ba = (s16) (((u32) (alpha & 0xFF)) + high);\n",
        "}\n}\n}\nbreak;\n",
        "case 2:\nbaseBlue = 0;\nconsume(baseBlue);\nbreak;\n",
        "}\n}\n",
    );

    fn children(source: &str, header: &str) -> Vec<String> {
        variants(&cs(source), &cs("draw"), &cs(header))
            .into_iter()
            .map(|(_, code)| code.iter().collect())
            .collect()
    }

    #[test]
    fn reuses_only_the_finished_blue_carrier() {
        let child = SAMPLE
            .replace("s16 overlayBlue;\n", "")
            .replace("overlayBlue", "baseBlue");
        assert_eq!(children(SAMPLE, HEADER), [child]);
    }

    #[test]
    fn rejects_live_or_observable_carriers_and_ambiguous_bindings() {
        for source in [
            SAMPLE.replace("}\n}\n}\nbreak;", "}\n}\nconsume(baseBlue);\n}\nbreak;"),
            SAMPLE.replace("baseBlue = (word", "consume(&baseBlue);\nbaseBlue = (word"),
            SAMPLE.replace("s16 baseBlue;", "volatile s16 baseBlue;"),
            SAMPLE.replace("s16 overlayBlue;", "volatile s16 overlayBlue;"),
            SAMPLE.replace("case 1:\n{\n", "case 1:\n{\nvolatile s16 baseBlue;\n"),
            SAMPLE.replace("high >>= 8;", "high >>= 8;\nconsume(overlayBlue);"),
            SAMPLE
                .replace("if (mode != 0x60)", "goto inner;\nif (mode != 0x60)")
                .replace("{\ns32 high = (s32)", "inner:\n{\ns32 high = (s32)"),
            SAMPLE.replace("case 2:\nbaseBlue = 0;\n", "case 2:\n"),
            SAMPLE
                .replace("}\n}\n}\nbreak;", "}\n}\ngoto inner;\n}\nbreak;")
                .replace("{\ns32 high = (s32)", "inner:\n{\ns32 high = (s32)"),
        ] {
            assert!(children(&source, HEADER).is_empty(), "{source}");
        }
        let hidden_access = format!("{HEADER}\n#define consume(x) (baseBlue + (x))\n");
        assert!(children(SAMPLE, &hidden_access).is_empty());
        let volatile = HEADER.replace("signed short", "volatile signed short");
        assert!(children(SAMPLE, &volatile).is_empty());
    }
}
