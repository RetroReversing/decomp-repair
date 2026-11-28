//! mask_helper_return_width.py: an inline mask helper whose return type is narrower than its mask.
use super::csource::blank;
use super::integer_repair_support::edit;
use super::pattern_repairs::{finditer, re, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "mask_helper_return_width";

/// `variants(source, name, header='')`: `[(family, source)]`, one per helper whose return type is widened (deduplicated).
pub fn variants(source: &[char]) -> Vec<(Text, Text)> {
    let helper = re(concat!(
        r"(?P<head>(?:inline\s+static|static\s+inline|inline)\s+)(?P<type>unsigned\s+char|signed\s+char|char|u8|s8)(?P<gap>\s+)",
        r"(?P<name>[A-Za-z_]\w*)\s*\(\s*(?:u16|s16|unsigned\s+short|short|s32|u32|int|unsigned(?:\s+int)?)\s+(?P<arg>[A-Za-z_]\w*)\s*\)\s*",
        r"\{\s*return\s+(?P=arg)\s*&\s*(?:0[xX][fF]{4}|65535)[uU]?\s*;\s*\}"
    ));
    let ty = helper.names["type"];
    let clean = blank(source);
    let mut out: Vec<Text> = vec![];
    for m in finditer(&helper, &clean, 0, clean.len()) {
        let (s, e) = span(&m, ty);
        let c = edit(source, &[(s, e, cs("unsigned short"))]);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out.into_iter().filter(|c| c != source).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_helper_return_width.variants" => Some(list(&variants(&text(a[0])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
