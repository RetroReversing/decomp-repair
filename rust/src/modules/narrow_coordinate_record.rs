//! narrow_coordinate_record.py: combine a bounded record index with a real staged coordinate address.
//! Public Python-named function: `variants(source, name, header='', flags=None)`.
use super::csource::blank;
use super::integer_repair_support::{edit, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::reuse_coordinate_address::variants as address_variants;
use super::wave31a_util::parse_flags;

type Text = Vec<char>;

const FAMILY: &str = "narrow_coordinate_record";

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}
fn lit(s: &str) -> Text {
    s.chars().collect()
}

/// `variants(source, name, header='', flags=None)`.
pub fn variants(source: &[char], name: &[char], header: &[char], flags: &[Text]) -> Vec<(String, Text)> {
    let mut result = vec![];
    let pattern = re(&format!(
        r"\bu32\s+(__repair_coordinate_record_offset)\s*,\s*(__repair_coordinate_record_index)\s*;\s*\2\s*=\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*;\s*do\s*\{{\s*\1\s*=\s*\2\s*\*\s*sizeof\s*\(\s*({IDENT})\s*\)\s*;\s*\}}\s*while\s*\(\s*0\s*\)\s*;"
    ));
    let index_word = re(r"\b__repair_coordinate_record_index\b");
    for (_, child) in address_variants(source, name, header, flags) {
        let clean = blank(&child);
        for m in finditer(&pattern, &clean, 0, clean.len()) {
            if index_word.find_all(&clean).len() != 3 {
                continue;
            }
            let (s, e) = span(&m, 0);
            let replacement = cat(&[
                &lit("u32 "), group(&clean, &m, 1), &lit("; u16 "), group(&clean, &m, 2), &lit("; "), group(&clean, &m, 2),
                &lit(" = "), group(&clean, &m, 3), &lit("; do { "), group(&clean, &m, 1), &lit(" = (u32)"), group(&clean, &m, 2),
                &lit(" * sizeof("), group(&clean, &m, 4), &lit("); } while (0);"),
            ]);
            result.push((FAMILY.to_string(), edit(&child, &[(s, e, replacement)])));
        }
    }
    result.truncate(6);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_coordinate_record.variants" => {
            if a.len() != 4 || a[0] == "none" || a[1] == "none" || a[2] == "none" {
                return Some("ni".into());
            }
            let Some(flags) = parse_flags(a[3]) else { return Some("ni".into()) };
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
