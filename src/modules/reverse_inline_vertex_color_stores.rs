//! Reverse two packed color stores in a single-use inline output helper.
use std::collections::BTreeSet;

use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{contains, finditer, group, re, re_m, span};
use super::vertex_texture_scalar_stores::{scalar_texture_layout, texture_cursors};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "reverse_inline_vertex_color_stores";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 110,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    if !contains(source, "->ba") || !contains(source, "->rg") {
        return vec![];
    }
    let Some(function) = view(source, name) else { return vec![] };
    if !contains(function.body(), "->ba,") || !contains(function.body(), "->rg")
        || !scalar_texture_layout(&function.clean, header, function.opening)
    {
        return vec![];
    }
    let clean = &function.clean;
    let header = super::csource::blank(header);
    let context = [&header[..], &['\n'], &clean[..]].concat();
    if contains(&context, "##") || re_m(r"^[ \t]*#[ \t]*include\b").search(&context, 0).is_some() {
        return vec![];
    }
    let signature = re_m(&format!(concat!(
        r"^[ \t]*static[ \t]+(?:__inline__|inline)[ \t]+void[ \t]+({id})\(",
        r"s16\s*\*\s*({id}),\s*s16\s*\*\s*({id}),\s*u16\s+({id}),\s*u(?:8|16)\s+({id}),",
        r"\s*u16\s+({id}),\s*u(?:8|16)\s+({id})\)\s*\{{[ \t]*\r?\n",
        r"([ \t]*\*({id}) = \(s16\) \(\(\(s32\) \(({id}) << 0x10\) >> 8\) \+ ({id})\);[ \t]*\r?\n)",
        r"([ \t]*\*({id}) = \(s16\) \(\(\(s32\) \(({id}) << 0x10\) >> 8\) \+ ({id})\);[ \t]*\r?\n)",
        r"[ \t]*\}}"
    ), id = IDENT));
    let macro_names = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_names.find_all(&context).iter()
        .map(|hit| group(&context, hit, 1).to_vec())
        .collect();
    let cursors = texture_cursors(source, clean, &header, function.opening, function.end);
    let identifiers = re(IDENT);
    let mut result = vec![];
    for helper in finditer(&signature, clean, 0, function.opening) {
        let (start, end) = span(&helper, 0);
        let token = |i| group(clean, &helper, i);
        let expected = [[token(2), token(4), token(5)], [token(3), token(6), token(7)]];
        let written = [[token(9), token(10), token(11)], [token(13), token(14), token(15)]];
        let distinct: BTreeSet<_> = (1..=7).map(token).collect();
        if source[start..end] != clean[start..end] || distinct.len() != 7
            || written != expected && written != [expected[1], expected[0]]
            || identifiers.find_all(&clean[start..end]).iter()
                .any(|hit| macros.contains(group(&clean[start..end], hit, 0)))
        {
            continue;
        }
        let name: String = token(1).iter().collect();
        let use_of_helper = re(&format!(r"\b{name}\b"));
        // The two pointer parameters must name distinct ordinary fields of the same
        // output vertex. Reject a second caller or any other use of the helper.
        if use_of_helper.find_all(clean).len() != 2 || use_of_helper.search(&header, 0).is_some() {
            continue;
        }
        let call = re_m(&format!(concat!(
            r"^[ \t]*{name}\(\s*&({id})->(ba|rg),\s*&\1->(ba|rg),",
            r"(?:\s*{id}(?:\.{id})?,){{3}}\s*{id}(?:\.{id})?\);"
        ), name = name, id = IDENT));
        let calls = finditer(&call, clean, function.opening + 1, function.end);
        let [site] = calls.as_slice() else { continue };
        let cursor: String = group(clean, site, 1).iter().collect();
        let (call_start, call_end) = span(site, 0);
        let arguments = &clean[call_start..call_end];
        if group(clean, site, 2) == group(clean, site, 3) || !cursors.contains(&cursor)
            || identifiers.find_all(arguments).iter()
                .any(|hit| macros.contains(group(arguments, hit, 0)))
        {
            continue;
        }
        let (lo, mid) = span(&helper, 8);
        let (_, hi) = span(&helper, 12);
        let reversed = source[mid..hi].iter().chain(&source[lo..mid]).copied().collect();
        result.push((cs(FAMILY), edit(source, &[(lo, hi, reversed)])));
    }
    result
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    if name != "reverse_inline_vertex_color_stores.variants" {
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
    fn reverses_two_disjoint_inline_color_stores() {
        let header = cs("typedef signed short s16; typedef unsigned short u16; typedef unsigned char u8; typedef signed int s32;");
        let input = concat!(
            "typedef struct { s16 x, y, z; u16 flag; s16 s, t, rg, ba; } Output;\n",
            "extern Output *out;\n",
            "static __inline__ void put(s16 *b, s16 *r, u16 blue, u8 alpha, u16 red, u16 green) {\n",
            "*b = (s16) (((s32) (blue << 0x10) >> 8) + alpha);\n",
            "*r = (s16) (((s32) (red << 0x10) >> 8) + green);\n",
            "}\nvoid draw(u16 blue, u16 red, u16 green) {\n",
            "struct { u8 value; } alpha;\nalpha.value = 80;\n",
            "put(&out->ba, &out->rg, blue, alpha.value, red, green);\n}\n",
        );
        let run = |text: &str| variants(&cs(text), &cs("draw"), &header);
        let output = input.replace(
            "*b = (s16) (((s32) (blue << 0x10) >> 8) + alpha);\n*r = (s16) (((s32) (red << 0x10) >> 8) + green);",
            "*r = (s16) (((s32) (red << 0x10) >> 8) + green);\n*b = (s16) (((s32) (blue << 0x10) >> 8) + alpha);",
        );
        assert_eq!(run(input), vec![(cs(FAMILY), cs(&output))]);
        assert_eq!(run(&output), vec![(cs(FAMILY), cs(input))]);
        for unsafe_input in [
            input.replace("&out->rg", "&out->ba"),
            input.replace("&out->rg", "&other->rg"),
            input.replace("extern Output *out;", "extern volatile Output *out;"),
            input.replace("put(&out", "Output *out;\nput(&out"),
            input.replace("*b =", "*b += "),
            input.replace("void draw", "void other(void) { put(p, p, h, l, h, l); }\nvoid draw"),
            input.replace("extern Output *out;", "#define blue red\nextern Output *out;"),
            input.replace("extern Output *out;", "#define value get_alpha()\nextern Output *out;"),
        ] {
            assert!(run(&unsafe_input).is_empty(), "{unsafe_input}");
        }
    }
}
