//! Try committing a staged RGB565 green channel after decoding the blue channel.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "delay_rgb565_green_commit_past_blue";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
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
    let mut result = vec![];
    for hit in finditer(&colors, clean, part.opening + 1, part.end) {
        let (start, end) = span(&hit, 0);
        let values = [2, 3, 5, 7].map(|i| group(clean, &hit, i));
        if !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || source[start..end] != clean[start..end]
            || values.iter().copied().collect::<BTreeSet<_>>().len() != values.len()
            || names.find_all(&clean[start..end]).iter().any(|word| {
                macros.contains(group(&clean[start..end], word, 0))
            })
        {
            continue;
        }
        let value_types = ["u32", "u16", "u16", "u16"];
        if values.into_iter().zip(value_types).any(|(name, ty)| {
            address_taken(part.body(), name)
                || !declared(&part, name, start, header).is_some_and(|(kind, stars)| {
                    stars.is_empty() && kind == cs(ty)
                })
        }) {
            continue;
        }
        // Both statements read scalars in this scope. The blue decode reads the
        // original word and cannot change the staged green value or its destination.
        let (lo, mid) = span(&hit, 4);
        let replacement = source[mid..end].iter().chain(&source[lo..mid]).copied().collect();
        result.push((cs(FAMILY), edit(source, &[(lo, end, replacement)])));
        if result.len() == 12 {
            break;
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
