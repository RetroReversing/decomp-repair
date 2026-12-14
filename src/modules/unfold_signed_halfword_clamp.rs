//! Store a scaled color halfword before testing the signed saturation threshold.
use super::integer_abi::scalar;
use super::integer_repair_support::{address_taken, edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re, re_m, rstrip, span};
use super::{cs, RustRepairMeta};
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "unfold_signed_halfword_clamp";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 114,
    lanes: &["local", "beam"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "? 0xFF : (u16)") && !contains(source, "? 255 : (u16)") {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let context = [&clean[..part.opening], &['\n'], &super::csource::blank(header)].concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some()
        || [("u16", (16, false)), ("s16", (16, true)), ("s32", (32, true))]
            .into_iter()
            .any(|(name, layout)| scalar(&cs(name), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }
    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_name.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let names = re(IDENT);
    let pattern = re_m(&format!(concat!(
        r"^[ \t]*({id}) = \(s32\) \(\(s16\) ({id}) \* {id}\) / (?:4096|0x1000);\r?\n",
        r"(([ \t]*)\2 = \(\(s16\) \1 >= (0x100|256)\) \? (0xFF|255) : \(u16\) \1;)(\r?\n)"
    ), id = IDENT));
    let string = |chars: &[char]| chars.iter().collect::<String>();
    let mut out = Vec::new();
    for hit in finditer(&pattern, clean, part.opening, part.end) {
        let (start, end) = span(&hit, 0);
        let (lo, hi) = span(&hit, 3);
        let temporary = group(clean, &hit, 1);
        let destination = group(clean, &hit, 2);
        if temporary == destination
            || !matches!(rstrip(&clean[..start]).last(), Some(';' | '{' | '}'))
            || source[start..end] != clean[start..end]
            || names.find_all(&clean[start..end]).iter().any(|word| {
                macros.contains(group(&clean[start..end], word, 0))
            })
            || [temporary, destination].into_iter().any(|var| address_taken(part.body(), var))
        {
            continue;
        }
        let is_local = |var: &[char], layout| {
            declared(&part, var, lo, header).is_some_and(|(kind, stars)| {
                stars.is_empty() && scalar(&kind, &context, Some(&arch), &[]) == Some(layout)
            })
        };
        if !is_local(temporary, (32, true)) || !is_local(destination, (16, false)) {
            continue;
        }
        let tmp = string(temporary);
        let dst = string(destination);
        let indent = string(group(clean, &hit, 4));
        let bound = string(group(clean, &hit, 5));
        let saturation = string(group(clean, &hit, 6));
        let line_break = string(group(clean, &hit, 7));
        let lines = format!(
            "{indent}{dst} = (u16) {tmp};{line_break}{indent}if ((s16) {tmp} >= {bound}) {{\
             {line_break}{indent}{dst} = {saturation};{line_break}{indent}}}"
        );
        out.push((cs(FAMILY), edit(source, &[(lo, hi, cs(&lines))])));
        if out.len() == 8 {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "unfold_signed_halfword_clamp.variants" {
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

    const HEADER: &str = "typedef signed int s32; typedef signed short s16; typedef unsigned short u16;";
    const CLAMP: &str = "    shade = ((s16) scaled >= 0x100) ? 0xFF : (u16) scaled;";
    const SPLIT: &str = concat!(
        "    shade = (u16) scaled;\n",
        "    if ((s16) scaled >= 0x100) {\n",
        "    shade = 0xFF;\n",
        "    }"
    );

    fn candidate(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &cs(HEADER))
    }

    #[test]
    fn writes_a_halfword_then_overwrites_the_out_of_range_value() {
        let source = format!("void f(s32 light) {{\n    u16 shade;\n    s32 scaled;\n    scaled = (s32) ((s16) shade * light) / 4096;\n{CLAMP}\n}}");
        let expected = source.replace(CLAMP, SPLIT);
        assert_eq!(candidate(&source), vec![(cs(FAMILY), cs(&expected))]);
        assert!(candidate(&source.replace("u16 shade;", "volatile u16 shade;")).is_empty());
        assert!(candidate(&source.replace("u16 shade;", "u16 shade;\n    escape(&shade);")).is_empty());
        assert!(candidate(&source.replace("    scaled =", "    if (light)\n    scaled =")).is_empty());
    }
}
