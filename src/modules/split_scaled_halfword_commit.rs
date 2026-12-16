//! Commit a narrowed fixed-point shade once, after testing the separate quotient.
//! GCC can allocate the quotient and the destination differently when only one
//! branch's result reaches the destination.
use std::collections::BTreeSet;

use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "split_scaled_halfword_commit";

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

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "/ 4096;") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let header = super::csource::blank(header);
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || [(cs("s16"), 16, true), (cs("u16"), 16, false), (cs("s32"), 32, true)]
            .into_iter().any(|(ty, bits, signed)|
                scalar(&ty, &context, Some(&cs("mips")), &[]) != Some((bits, signed)))
    {
        return vec![];
    }
    let macros: BTreeSet<_> = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"))
        .find_all(&context).iter().map(|hit| group(&context, hit, 1).to_vec()).collect();
    let identifier = re(IDENT);
    let pattern = re_m(&format!(concat!(
        r"^([ \t]*)do \{{[ \t]*\r?\n",
        r"[ \t]*({id}) = \(s32\) \(\(s16\) {id} \* {id}\) / 4096;[ \t]*\r?\n",
        r"\1\}} while \(0\);[ \t]*(\r?\n)",
        r"(\1({id}) = \(u16\) \2;[ \t]*\r?\n)",
        r"(\1if \(\(s16\) \2 >= (?:0x100|256)\) \{{[ \t]*\r?\n",
        r"([ \t]*)\5 = (?:0xFF|255);[ \t]*\r?\n)",
        r"\1\}}(?=[ \t]*\r?\n)(?!\s*else\b)"
    ), id = IDENT));
    let sites = finditer(&pattern, clean, part.opening + 1, part.end);
    if sites.is_empty() {
        return vec![];
    }
    let mut output = vec![];
    for hit in sites {
        let (begin, end) = span(&hit, 0);
        let (edit_start, _) = span(&hit, 4);
        let quotient = group(clean, &hit, 2);
        let destination = group(clean, &hit, 5);
        if source[begin..end] != clean[begin..end] || quotient == destination
            || identifier.find_all(&clean[begin..end]).iter()
                .any(|word| macros.contains(group(&clean[begin..end], word, 0)))
        {
            continue;
        }
        let ordinary = |name: &[char], ty: &str| {
            !address_taken(part.body(), name)
                && declared(&part, name, begin, &header) == Some((cs(ty), vec![]))
        };
        if !ordinary(quotient, "s32") || !ordinary(destination, "u16") {
            continue;
        }
        let indent = group(clean, &hit, 1);
        let newline = group(clean, &hit, 3);
        let assignment = &group(clean, &hit, 4)[indent.len()..];
        let clamp = group(clean, &hit, 6);
        let inner_indent = group(clean, &hit, 7);
        let replacement = [
            clamp, indent, &cs("} else {"), newline, inner_indent, assignment, indent, &['}'],
        ].concat();
        output.push((cs(FAMILY), edit(source, &[(edit_start, end, replacement)])));
    }
    output
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "split_scaled_halfword_commit.variants" {
        return None;
    }
    let [source, name, header] = args else { return None };
    Some(list(&variants(&text(source), &text(name), &text(header)),
        |(family, child)| tuple(&[s(family), s(child)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const INPUT: &str = concat!(
        "void shade(u16 raw, s32 scale) {\n",
        "    s32 value;\n    u16 green;\n",
        "    do {\n        value = (s32) ((s16) raw * scale) / 4096;\n    } while (0);\n",
        "    green = (u16) value;\n    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    }\n",
        "    consume(green);\n}\n",
    );

    fn run(source: &str) -> Vec<(Text, Text)> {
        let header = cs("typedef short s16; typedef unsigned short u16; typedef int s32;");
        variants(&cs(source), &cs("shade"), &header)
    }

    #[test]
    fn commits_the_same_halfword_in_both_clamp_paths() {
        let output = INPUT.replace(
            "    green = (u16) value;\n    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    }",
            "    if ((s16) value >= 0x100) {\n        green = 0xFF;\n    } else {\n        green = (u16) value;\n    }",
        );
        assert_eq!(run(INPUT), vec![(cs(FAMILY), cs(&output))]);
    }

    #[test]
    fn resolves_same_name_locals_in_disjoint_blocks() {
        let source = INPUT.replace("    do {", "    { u16 green; consume(green); }\n    do {");
        assert_eq!(run(&source).len(), 1);
    }

    #[test]
    fn requires_an_ordinary_local_and_direct_quotient_test() {
        for (old, new) in [
            ("u16 green;", "volatile u16 green;"),
            ("consume(green);", "consume(&green);"),
            ("(s16) value >=", "(s16) green >="),
            ("    consume(green);", "    else { consume(green); }"),
            ("        green = 0xFF;", "        green = consume(value);"),
        ] {
            assert!(run(&INPUT.replace(old, new)).is_empty(), "{new}");
        }
    }
}
