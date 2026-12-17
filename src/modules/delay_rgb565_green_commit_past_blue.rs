//! Schedule the commit of a staged RGB565 green channel around the blue decode.
use std::collections::{BTreeMap, BTreeSet};

use super::integer_abi::scalar;
use super::integer_repair_support::{
    address_taken, edit, locals_for, macro_argument_mentions, view, View, IDENT,
};
use super::narrow_projected_base_shade::{arm_flow, independent_arms};
use super::paired_case_shade_lifetimes::arms;
use super::reuse_disjoint_color_scalar::{arm_at, switch_arms};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{close, contains, finditer, group, re, re_m, rstrip, span, Edit};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const ADVANCE_GREEN: &str = "advance_rgb565_green_before_blue_copy";
const DEFER_GREEN: &str = "defer_staged_rgb565_green_commit";
const FAMILY: &str = "delay_rgb565_green_commit_past_blue";
const FUSE_GREEN: &str = "fuse_staged_rgb565_green_at_decode";
const FUSE_BEFORE_BLUE_MASK: &str = "fuse_rgb565_green_before_in_place_blue";
const FUSE_REPEATED_BEFORE_BLUE_MASK: &str = "fuse_repeated_rgb565_green_before_in_place_blue";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[
        FAMILY, ADVANCE_GREEN, DEFER_GREEN, FUSE_GREEN,
        FUSE_BEFORE_BLUE_MASK, FUSE_REPEATED_BEFORE_BLUE_MASK,
    ],
    needs: &["source", "name", "header"],
    order: 137,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x7E0) >> 3")
        || !(contains(source, "& 0x1F) * 8;") || contains(source, "&= 0x1F;"))
    {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    let types = [("u16", (16, false)), ("u32", (32, false))];
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || types.into_iter().any(|(name, kind)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(kind))
    {
        return vec![];
    }

    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_name.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let names = re(IDENT);
    let colors = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = \(u32\) \(({id}) & 0x7E0\) >> 3;\r?\n",
        r"(\1({id}) = \(u16\) \2;\r?\n)",
        r"(\1({id}) = \(\3 & 0x1F\) \* 8;\r?\n)",
    ), id = IDENT));
    let copied_blue = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = \(u32\) \(({id}) & 0x7E0\) >> 3;\r?\n",
        r"(\1({id}) = \(\3 & 0x1F\) \* 8;\r?\n",
        r"\1({id}) = \5;\r?\n)",
        r"(\1({id}) = \(u16\) \2;\r?\n)",
    ), id = IDENT));
    let before_scale = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = \(u32\) \(({id}) & 0x7E0\) >> 3;\r?\n",
        r"(\1({id}) = \(u16\) \2;\r?\n)",
        r"\1({id}) = \(\3 & 0x1F\) \* 8;\r?\n",
        r"\1do \{{\r?\n[ \t]*({id}) = \(u32\) \(({id}) & 0xF800\) >> 8;\r?\n",
        r"\1\}} while \(0\);\r?\n",
        r"\1({id}) = \(u16\) \(\(u32\) \(\8 & 0x7E0\) >> 3\);\r?\n",
        r"\1do \{{\r?\n[ \t]*({id}) = \(\8 & 0x1F\) \* 8;\r?\n",
        r"\1\}} while \(0\);\r?\n",
        r"(?=\1if \({id} != 0x1000\) \{{)",
    ), id = IDENT));
    let mut result = vec![];
    for (pattern, family, groups) in [
        (&colors, FAMILY, &[2, 3, 5, 7][..]),
        (&copied_blue, ADVANCE_GREEN, &[2, 3, 5, 6, 8][..]),
        (&before_scale, DEFER_GREEN, &[2, 3, 5, 6, 7, 8, 9, 10][..]),
    ] {
        if family != FAMILY && re_m(r"^[ \t]*#|\btypedef\b").search(part.body(), 0).is_some() {
            continue;
        }
        if family == DEFER_GREEN && scalar(&cs("s16"), &context, Some(&arch), &[]) != Some((16, true)) {
            continue;
        }
        let mut count = 0;
        for hit in finditer(pattern, clean, part.opening + 1, part.end) {
            let (start, end) = span(&hit, 0);
            let values: Vec<_> = groups.iter().map(|&i| group(clean, &hit, i)).collect();
            if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
                || source[start..end] != clean[start..end]
                || values.iter().copied().collect::<BTreeSet<_>>().len() != values.len()
                || names.find_all(&clean[start..end]).iter().any(|word| {
                    macros.contains(group(&clean[start..end], word, 0))
                })
            {
                continue;
            }
            if values.into_iter().enumerate().any(|(i, name)| {
                let ty = match (family, i) {
                    (_, 0) => "u32",
                    (DEFER_GREEN, 7) => "s16",
                    _ => "u16",
                };
                address_taken(part.body(), name)
                    || !declared(&part, name, start, header).is_some_and(|(kind, stars)| {
                        stars.is_empty() && kind == cs(ty)
                    })
            }) {
                continue;
            }
            // The intervening decodes have distinct local destinations and use
            // only their packed inputs, so they cannot observe the green copy.
            let (lo, mid) = span(&hit, 4);
            let replacement = source[mid..end].iter().chain(&source[lo..mid]).copied().collect();
            result.push((cs(family), edit(source, &[(lo, end, replacement)])));
            count += 1;
            if count == 12 {
                break;
            }
        }
    }
    result.extend(fuse_early_green(source, &part, &context, &macros));
    result.extend(fuse_green_before_blue_mask(source, &part, &context, &macros));
    result
}

fn fuse_green_before_blue_mask(
    source: &[char],
    part: &View,
    context: &[char],
    macros: &BTreeSet<Text>,
) -> Vec<(Text, Text)> {
    if !contains(part.body(), "&= 0x1F;")
        || re_m(r"^[ \t]*#[ \t]*undef\b|\\\r?\n|\b(?:__LINE__|__COUNTER__)\b")
            .search(context, 0).is_some()
        || re(r"\b(?:typedef|asm|__asm__?|setjmp|_setjmp|sigsetjmp|longjmp|__LINE__|__COUNTER__)\b")
            .search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let clean = &part.clean;
    let pair = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = (\(u32\) \(({id}) & 0x7E0\) >> 3);(\r?\n)",
        r"\1({id}) = \(u16\) (\2);(\r?\n)"
    ), id = IDENT));
    let pairs = finditer(&pair, clean, part.opening + 1, part.end);
    if pairs.is_empty() {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b[^\n]*").find_all(context);
    let declarations = locals_for(part);
    let names = re(IDENT);
    let mut singles = Vec::new();
    let mut groups: BTreeMap<Text, Vec<Edit>> = BTreeMap::new();
    for hit in &pairs {
        let (start, end) = span(hit, 0);
        let raw = group(clean, hit, 4);
        let green = group(clean, hit, 6);
        let temporary = group(clean, hit, 2);
        let raw_word: String = raw.iter().collect();
        let indent: String = group(clean, hit, 1).iter().collect();
        let blue = re(&format!(r"^{indent}{raw_word} &= 0x1F;\r?\n{indent}{IDENT} = {raw_word} \* 8;"));
        if blue.match_at(&clean[end..part.end], 0).is_none()
            || [raw, green, temporary].into_iter().collect::<BTreeSet<_>>().len() != 3
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || source[start..end] != clean[start..end]
            || names.find_all(&clean[start..end]).iter()
                .any(|word| macros.contains(group(&clean[start..end], word, 0)))
            || [(raw, "u16"), (green, "u16"), (temporary, "u32")].into_iter().any(|(word, ty)| {
                !declared(part, word, start, context).is_some_and(|(actual, stars)| {
                    actual == cs(ty) && stars.is_empty()
                })
            })
        {
            continue;
        }
        let tmp: String = temporary.iter().collect();
        let token = re(&format!(r"\b{tmp}\b"));
        let Some(decl) = declarations.iter().find(|decl| decl.name(part) == temporary) else {
            continue;
        };
        if definitions.iter().any(|def| token.search(group(context, def, 0), 0).is_some())
            || macro_argument_mentions(context, part.body(), &token)
            || re(&format!(r"(?&)\s*\(*\s*{tmp}\b")).search(part.body(), 0).is_some()
        {
            continue;
        }
        // Each write to the temporary is read by the adjacent narrowed copy.
        // Count all pairs, including decodes that do not use an in-place blue mask.
        let mut occurrences = vec![decl.name_span.0];
        for other in pairs.iter().filter(|pair| group(clean, pair, 2) == temporary) {
            if !matches!(rstrip(&clean[..span(other, 0).0]).last(), Some(';' | '{' | '}')) {
                continue;
            }
            occurrences.push(span(other, 2).0);
            occurrences.push(span(other, 7).0);
        }
        occurrences.sort_unstable();
        let actual: Vec<_> = token.find_all(part.body()).iter()
            .map(|word| part.opening + 1 + span(word, 0).0).collect();
        if occurrences != actual {
            continue;
        }
        let replacement = [
            group(clean, hit, 1), green, &cs(" = (u16) ("),
            group(clean, hit, 3), &cs(");"), group(clean, hit, 8),
        ].concat();
        let edit = (start, end, replacement);
        groups.entry(green.to_vec()).or_default().push(edit.clone());
        singles.push(edit);
        if singles.len() == 12 {
            break;
        }
    }
    let mut children: Vec<_> = singles.into_iter()
        .map(|site| (cs(FUSE_BEFORE_BLUE_MASK), edit(source, &[site]))).collect();
    children.extend(groups.into_values().filter(|sites| sites.len() > 1)
        .map(|sites| (cs(FUSE_REPEATED_BEFORE_BLUE_MASK), edit(source, &sites))));
    children
}


fn fuse_early_green(
    source: &[char],
    part: &View,
    context: &[char],
    macros: &BTreeSet<Text>,
) -> Vec<(Text, Text)> {
    let clean = &part.clean;
    let staged = re_m(&format!(concat!(
        r"^([ \t]*)({id}) = (\(u32\) \(({id}) & 0x7E0\) >> 3);(\r?\n)",
        r"\1({id}) = \(\4 & 0x1F\) \* 8;\r?\n",
        r"\1do \{{\r?\n[ \t]*({id}) = \(u32\) \(({id}) & 0xF800\) >> 8;\r?\n",
        r"\1\}} while \(0\);\r?\n",
        r"\1({id}) = \(u16\) \(\(u32\) \(\8 & 0x7E0\) >> 3\);\r?\n",
        r"\1do \{{\r?\n[ \t]*({id}) = \(\8 & 0x1F\) \* 8;\r?\n",
        r"\1\}} while \(0\);\r?\n",
        r"(\1({id}) = \(u16\) \2;\r?\n)",
        r"(?=\1if \({id} != 0x1000\) \{{)",
    ), id = IDENT));
    let hits = finditer(&staged, clean, part.opening + 1, part.end);
    let arch = cs("mips");
    if hits.is_empty()
        || scalar(&cs("s16"), context, Some(&arch), &[]) != Some((16, true))
        || re(r"\btypedef\b[^;{}]*\b(?:const|volatile|_Atomic)\b[^;{}]*\b(?:s16|u16|u32)\s*;")
            .search(context, 0).is_some()
        || re_m(r"^[ 	]*#|\btypedef\b").search(part.body(), 0).is_some()
    {
        return vec![];
    }
    let definitions = re_m(r"^[ \t]*#[ \t]*define\b(?:[^\r\n\\]|\\[^\r\n]|\\\r?\n)*");
    let control = re(r"\b(?:goto|break|continue|return|case|default|setjmp|longjmp|asm|__asm__?)\b");
    let definitions = definitions.find_all(context);
    if definitions.iter().any(|hit| control.search(group(context, hit, 0), 0).is_some()) {
        return vec![];
    }
    let Some(scopes) = switch_arms(clean, part.opening, part.end) else { return vec![] };
    let declarations = locals_for(part);
    let names = re(IDENT);
    let mut children = vec![];
    for hit in hits {
        let (start, end) = span(&hit, 0);
        let raw = group(clean, &hit, 2);
        let output = group(clean, &hit, 12);
        let raw_word: String = raw.iter().collect();
        let output_word: String = output.iter().collect();
        let protected = re(&format!(r"\b(?:{raw_word}|{output_word})\b"));
        let values: BTreeSet<_> = [2, 4, 6, 7, 8, 9, 10, 12].into_iter()
            .map(|i| group(clean, &hit, i)).collect();
        if values.len() != 8
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || source[start..end] != clean[start..end]
            || names.find_all(&clean[start..end]).iter()
                .any(|word| macros.contains(group(&clean[start..end], word, 0)))
            || definitions.iter().any(|def| protected.search(group(context, def, 0), 0).is_some())
            || macro_argument_mentions(context, part.body(), &protected)
            || values.iter().any(|word| address_taken(part.body(), word))
            || [(raw, "u32"), (output, "u16")].iter().any(|(word, ty)| {
                !declared(part, word, start, context).is_some_and(|(actual, stars)| {
                    actual == cs(ty) && stars.is_empty()
                })
            })
        {
            continue;
        }
        let mut raw_declarations = declarations.iter().filter(|decl| decl.name(part) == raw);
        let Some(decl) = raw_declarations.next() else { continue };
        if raw_declarations.next().is_some() {
            continue;
        }
        let Some(arm) = arm_at(&scopes, start) else { continue };
        let Some(switch_end) = close(clean, arm.2, '{', '}') else { continue };
        let Some(ranges) = arms(clean, arm.2, switch_end) else { continue };
        let word = re(&format!(r"\b{raw_word}\b"));
        let bindings = re(&format!(
            r"\b{IDENT}(?:[ \t]+|\s*\*+\s*)(?:\([ \t*]*)*{raw_word}\b[ \t]*(?=[,;=)\[])"
        ));
        if !independent_arms(part, &ranges, raw, decl.name_span.0, &word, &bindings) {
            continue;
        }
        let Some((flow, offset)) = arm_flow(&clean[arm.0..arm.1], raw) else { continue };
        // Other arms can assign the staging local independently. This value
        // must be dead after the copy on every path in the selected arm.
        let (copy_start, copy_end) = span(&hit, 11);
        let Some(copy) = flow.at(offset + span(&hit, 12).0 - arm.0) else { continue };
        if !copy.uses.contains(raw)
            || copy.successors.iter().any(|&next| flow.nodes[next].live.contains(raw))
        {
            continue;
        }
        let line_end = span(&hit, 5).1;
        let replacement = [
            group(clean, &hit, 1), output, &cs(" = (u16) ("),
            group(clean, &hit, 3), &cs(");"), group(clean, &hit, 5),
        ].concat();
        children.push((cs(FUSE_GREEN), edit(source, &[
            (start, line_end, replacement), (copy_start, copy_end, vec![]),
        ])));
        if children.len() == 12 {
            break;
        }
    }
    children
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "delay_rgb565_green_commit_past_blue.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(
        &variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)]),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuses_green_decodes_before_repeated_in_place_blue_masks() {
        let source = concat!(
            "void f(int mode) {\nu16 a;\nu16 b;\nu32 stage;\nu16 green;\nu16 blue;\n",
            "switch (mode) {\ncase 0: {\na = input();\n",
            "stage = (u32) (a & 0x7E0) >> 3;\ngreen = (u16) stage;\n",
            "a &= 0x1F;\nblue = a * 8;\nbreak;\n}\n",
            "case 1: {\nb = input();\n",
            "stage = (u32) (b & 0x7E0) >> 3;\ngreen = (u16) stage;\n",
            "b &= 0x1F;\nblue = b * 8;\nbreak;\n}\n",
            "default: {\na = input();\n",
            "stage = (u32) (a & 0x7E0) >> 3;\ngreen = (u16) stage;\n",
            "blue = (a & 0x1F) * 8;\nbreak;\n}\n}\nconsume(green, blue);\n}\n",
        );
        let types = "typedef unsigned short u16; typedef unsigned int u32;";
        let select = |source: &str, header: &str| variants(&cs(source), &cs("f"), &cs(header))
            .into_iter().filter(|(family, _)| {
                *family == cs(FUSE_BEFORE_BLUE_MASK) || *family == cs(FUSE_REPEATED_BEFORE_BLUE_MASK)
            }).collect::<Vec<_>>();
        let expected = source
            .replacen("stage = (u32) (a & 0x7E0) >> 3;\ngreen = (u16) stage;", "green = (u16) ((u32) (a & 0x7E0) >> 3);", 1)
            .replace("stage = (u32) (b & 0x7E0) >> 3;\ngreen = (u16) stage;", "green = (u16) ((u32) (b & 0x7E0) >> 3);");
        let children = select(source, types);
        assert_eq!(children.len(), 3);
        assert!(children.contains(&(cs(FUSE_REPEATED_BEFORE_BLUE_MASK), cs(&expected))));
        for invalid in [
            source.replace("consume(green, blue);", "consume(stage, blue);"),
            source.replace("consume(green, blue);", "consume(&(stage), blue);"),
            source.replacen("stage = (u32)", "if (mode)\nstage = (u32)", 1),
            source.replace("u32 stage;", "volatile u32 stage;"),
        ] {
            assert!(select(&invalid, types).is_empty());
        }
        let macro_observer = format!("{types}\n#define OBSERVE() consume(stage)");
        assert!(select(source, &macro_observer).is_empty());
    }


    #[test]
    fn fuses_the_green_commit_at_a_dead_staging_value() {
        let header = cs("typedef unsigned short u16; typedef short s16; typedef unsigned int u32;");
        let input = concat!(
            "u32 f(int mode, u16 packed, u16 neighbor, int scale) {\n",
            "u32 raw;\nu16 green;\nu16 blue;\nu16 nextRed;\nu16 nextGreen;\ns16 nextBlue;\nu32 result;\n",
            "switch (mode) {\ncase 1:\n{\n",
            "raw = (u32) (packed & 0x7E0) >> 3;\n",
            "blue = (packed & 0x1F) * 8;\n",
            "do {\nnextRed = (u32) (neighbor & 0xF800) >> 8;\n} while (0);\n",
            "nextGreen = (u16) ((u32) (neighbor & 0x7E0) >> 3);\n",
            "do {\nnextBlue = (neighbor & 0x1F) * 8;\n} while (0);\n",
            "green = (u16) raw;\n",
            "if (scale != 0x1000) {\ngreen *= scale;\n}\n",
            "result = green + blue + nextRed + nextGreen + nextBlue;\n}\nbreak;\n",
            "default:\nraw = 0;\nresult = raw;\nbreak;\n}\nreturn result;\n}\n",
        );
        let proposed = |code: &str| variants(&cs(code), &cs("f"), &header)
            .into_iter().filter(|(family, _)| *family == cs(FUSE_GREEN)).collect::<Vec<_>>();
        let expected = input.replace("raw = (u32) (packed & 0x7E0) >> 3;",
                                     "green = (u16) ((u32) (packed & 0x7E0) >> 3);")
                            .replace("green = (u16) raw;\n", "");
        assert_eq!(proposed(input), vec![(cs(FUSE_GREEN), cs(&expected))]);
        for invalid in [
            input.replace("result = green + blue", "result = raw + green + blue"),
            input.replace("u16 green;", "volatile u16 green;"),
            input.replace("result = green + blue", "observe(&green);\nresult = green + blue"),
            input.replace("nextGreen = (u16)", "raw = (u16)"),
            input.replace("if (scale", "after_copy:\nif (scale"),
        ] {
            assert!(proposed(&invalid).is_empty(), "{invalid}");
        }
    }

    #[test]
    fn commits_the_green_before_the_blue_decode_and_its_copy() {
        let types = cs("typedef unsigned short u16; typedef unsigned int u32;");
        let source = concat!(
            "u32 f(u16 packed) {\nu32 staged;\nu16 green;\nu16 rawBlue;\nu16 blue;\n",
            "staged = (u32) (packed & 0x7E0) >> 3;\n",
            "rawBlue = (packed & 0x1F) * 8;\nblue = rawBlue;\n",
            "green = (u16) staged;\nreturn green + blue;\n}\n",
        );
        let run = |code: &str| variants(&cs(code), &cs("f"), &types);
        let expected = source.replace(
            "rawBlue = (packed & 0x1F) * 8;\nblue = rawBlue;\ngreen = (u16) staged;",
            "green = (u16) staged;\nrawBlue = (packed & 0x1F) * 8;\nblue = rawBlue;",
        );
        assert_eq!(run(source), vec![(cs(ADVANCE_GREEN), cs(&expected))]);
        for code in [
            source.replace("blue = rawBlue;", "green = rawBlue;"),
            source.replace("blue = rawBlue;", "if (packed) blue = rawBlue;"),
            source.replace("u16 blue;", "volatile u16 blue;"),
            source.replace("return green + blue;", "observe(&green);\nreturn green + blue;"),
        ] {
            assert!(run(&code).is_empty(), "{code}");
        }
    }

    #[test]
    fn defers_a_green_copy_until_the_scaling_guard() {
        let header = cs("typedef unsigned short u16; typedef short s16; typedef unsigned int u32;");
        let body = concat!(
            "    blue = (packed & 0x1F) * 8;\n",
            "    do {\n        red = (u32) (next & 0xF800) >> 8;\n    } while (0);\n",
            "    nextGreen = (u16) ((u32) (next & 0x7E0) >> 3);\n",
            "    do {\n        nextBlue = (next & 0x1F) * 8;\n    } while (0);\n",
        );
        let copy = "    green = (u16) raw;\n";
        let source = format!(concat!(
            "u32 f(u16 packed, u16 next, int scale) {{\n",
            "    u32 raw;\n    u16 green;\n    u16 blue;\n    u16 red;\n    u16 nextGreen;\n    s16 nextBlue;\n",
            "    raw = (u32) (packed & 0x7E0) >> 3;\n",
            "{copy}{body}",
            "    if (scale != 0x1000) {{\n        green = green * scale;\n    }}\n",
            "    return green + blue + red + nextGreen + nextBlue;\n}}\n",
        ), copy = copy, body = body);
        let run = |text: &str| variants(&cs(text), &cs("f"), &header)
            .into_iter().filter(|(family, _)| *family == cs(DEFER_GREEN)).collect::<Vec<_>>();
        let expected = source.replace(&format!("{copy}{body}"), &format!("{body}{copy}"));
        assert_eq!(run(&source), vec![(cs(DEFER_GREEN), cs(&expected))]);
        for changed in [
            source.replace("s16 nextBlue;", "volatile s16 nextBlue;"),
            source.replace("nextBlue = (next", "green = (next"),
            source.replace("nextGreen = (u16)", "nextGreen = green + (u16)"),
            source.replace("nextGreen = (u16)", "label: nextGreen = (u16)"),
            source.replace("return green", "observe(&green);\n    return green"),
            source.replace("scale != 0x1000", "scale != 0x100"),
            format!("#define raw green\n{source}"),
        ] {
            assert!(run(&changed).is_empty(), "{changed}");
        }
    }

    #[test]
    fn delays_only_the_copy_from_the_staged_green() {
        let header = cs("typedef unsigned short u16; typedef unsigned int u32;");
        let input = concat!(
            "u32 f(u16 packed, u16 other) {\n",
            "    u32 staged;\n    u16 green;\n    u16 blue;\n",
            "    staged = (u32) (packed & 0x7E0) >> 3;\n",
            "    green = (u16) staged;\n",
            "    blue = (packed & 0x1F) * 8;\n",
            "    return (u32)green + blue;\n}\n",
        );
        let run = |source: &str| variants(&cs(source), &cs("f"), &header);
        let earlier = "    green = (u16) staged;\n    blue = (packed & 0x1F) * 8;\n";
        let later = "    blue = (packed & 0x1F) * 8;\n    green = (u16) staged;\n";
        assert_eq!(run(input), vec![(cs(FAMILY), cs(&input.replace(earlier, later)))]);
        for changed in [
            input.replace("(packed & 0x1F)", "(other & 0x1F)"),
            input.replace("u16 green;", "volatile u16 green;"),
            input.replace("u16 blue;", "u16 blue;\n    escape(&blue);"),
            input.replace("    staged = ", "    if (other)\n    staged = "),
            input.replace("    blue =", "    green ="),
            format!("#define blue green\n{input}"),
        ] {
            assert!(run(&changed).is_empty(), "{changed}");
        }
    }
}
