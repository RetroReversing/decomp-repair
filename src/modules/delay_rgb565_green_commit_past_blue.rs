//! Schedule the commit of a staged RGB565 green channel around the blue decode.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const ADVANCE_GREEN: &str = "advance_rgb565_green_before_blue_copy";
const DEFER_GREEN: &str = "defer_staged_rgb565_green_commit";
const FAMILY: &str = "delay_rgb565_green_commit_past_blue";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY, ADVANCE_GREEN, DEFER_GREEN],
    needs: &["source", "name", "header"],
    order: 137,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "& 0x7E0) >> 3") || !contains(source, "& 0x1F) * 8;") {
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
    result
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
