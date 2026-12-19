//! With an unsigned halfword input, the RGB565 green mask can follow the shift.
//! Offer sibling decodes together because the scheduler can couple their local usage.
use super::integer_abi::scalar;
use super::integer_repair_support::{edit, view, IDENT};
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{contains, finditer, group, re_m, span, Edit};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Channels = [Text; 3];
const FAMILY: &str = "shift_paired_rgb565_green_before_mask";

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
    if !contains(source, "0x7E0") || !contains(source, "0xF800") {
        return vec![];
    }
    let Some(part) = view(source, name) else {
        return vec![];
    };
    let clean = &part.clean;
    let context = [
        &clean[..part.opening],
        &['\n'],
        &super::csource::blank(header),
    ]
    .concat();
    let arch = cs("mips");
    if contains(&context, "##")
        || re_m(r"^[ \t]*#[ \t]*include\b")
            .search(&context, 0)
            .is_some()
        || [("u16", (16, false)), ("u32", (32, false))]
            .into_iter()
            .any(|(ty, layout)| scalar(&cs(ty), &context, Some(&arch), &[]) != Some(layout))
    {
        return vec![];
    }

    let macro_name = re_m(&format!(r"^[ \t]*#[ \t]*(?:define|undef)[ \t]+({IDENT})\b"));
    let macros: BTreeSet<_> = macro_name
        .find_all(&context)
        .iter()
        .map(|hit| group(&context, hit, 1))
        .collect();
    if ["u16", "u32"]
        .iter()
        .any(|ty| macros.contains(cs(ty).as_slice()))
    {
        return vec![];
    }

    let colors = re_m(&format!(
        concat!(
            r"^[ \t]*({id}) = \(u16\) \(\(u32\) \(({id}) & 0xF800\) >> 8\);\r?\n",
            r"(?:[ \t]*{id} = [^;{{}}\r\n]+;\r?\n){{0,8}}?",
            r"[ \t]*({id}) = (\(u16\) \(\(u32\) \(\2 & 0x7E0\) >> 3\));\r?\n",
            r"(?:[ \t]*{id} = [^;{{}}\r\n]+;\r?\n){{0,3}}?",
            r"[ \t]*({id}) = \(\2 & 0x1F\) \* 8;",
        ),
        id = IDENT
    ));

    let mut groups: BTreeMap<Channels, Vec<Edit>> = BTreeMap::new();
    for hit in finditer(&colors, clean, part.opening + 1, part.end) {
        let (lo, hi) = span(&hit, 4);
        let packed = group(clean, &hit, 2);
        let channels = [1, 3, 5].map(|i| group(clean, &hit, i).to_vec());
        if channels
            .iter()
            .any(|channel| channel == packed || macros.contains(channel.as_slice()))
            || channels[0] == channels[1]
            || channels[0] == channels[2]
            || channels[1] == channels[2]
            || macros.contains(packed)
            || ![packed, channels[1].as_slice()].into_iter().all(|local| {
                declared(&part, local, lo, header)
                    .is_some_and(|(ty, ptr)| ty == cs("u16") && ptr.is_empty())
            })
            || source[lo..hi] != clean[lo..hi]
        {
            continue;
        }
        let shifted = [cs("((").as_slice(), packed, &cs(" >> 3) & 0xFC)")].concat();
        groups.entry(channels).or_default().push((lo, hi, shifted));
    }

    // The transformed range is always 0 through 252. The destination
    // conversion therefore gives the same u16 as the original explicit cast.
    let mut children = Vec::new();
    for edits in groups.values() {
        if edits.len() != 2 {
            continue;
        }
        children.push((cs(FAMILY), edit(source, edits)));
        if children.len() == 8 {
            return children;
        }
    }
    for edits in groups.values() {
        for change in edits {
            children.push((cs(FAMILY), edit(source, std::slice::from_ref(change))));
            if children.len() == 8 {
                return children;
            }
        }
    }
    children
}

pub fn dispatch(method: &str, args: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    let [source, function, header] = args else {
        return None;
    };
    if method != "shift_paired_rgb565_green_before_mask.variants" {
        return None;
    }
    let children = variants(&text(source), &text(function), &text(header));
    Some(list(&children, |(family, candidate)| {
        tuple(&[s(family), s(candidate)])
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned short u16; typedef unsigned int u32;";
    const DECODE: &str = "\
red = (u16) ((u32) (color & 0xF800) >> 8);
index = original;
green = (u16) ((u32) (color & 0x7E0) >> 3);
aux = lookup(index);
blue = (color & 0x1F) * 8;
";

    fn propose(body: &str, kind: &str, header: &str) -> Vec<String> {
        let source = format!(
            "void render({kind} color, u16 original) {{\n\
            u16 red;\nu16 green;\nu16 blue;\nu16 index;\nu16 aux;\n{body}\n}}"
        );
        variants(&cs(&source), &cs("render"), &cs(header))
            .iter()
            .map(|(_, result)| result.iter().collect())
            .collect()
    }

    #[test]
    fn offers_two_decodes_together_and_independently() {
        let body = format!("if (original) {{\n{DECODE}}} else {{\n{DECODE}}}");
        let candidates = propose(&body, "u16", HEADER);
        assert_eq!(candidates.len(), 3);
        let counts: Vec<_> = candidates
            .iter()
            .map(|code| code.matches("((color >> 3) & 0xFC)").count())
            .collect();
        assert_eq!(counts, [2, 1, 1]);
    }

    #[test]
    fn requires_the_packed_source_and_known_unsigned_type() {
        assert!(propose(DECODE, "short", HEADER).is_empty());
        assert!(propose(
            &DECODE.replace("(color & 0x1F)", "(aux & 0x1F)"),
            "u16",
            HEADER
        )
        .is_empty());
        let aliases = format!("{HEADER}\n#define green next_green");
        assert!(propose(DECODE, "u16", &aliases).is_empty());
    }

    #[test]
    fn transformation_preserves_every_input_value() {
        for packed in 0..=65535u32 {
            assert_eq!((packed & 0x7E0) >> 3, (packed >> 3) & 0xFC);
        }
    }
}
