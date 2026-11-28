//! postinc_copy_merge.py: `t = G; G = t + 1;` written as the post-increment `t = G++;`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re_m, span};
use super::cs;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "postinc_copy_merge";
/// `LIMIT`.
pub const LIMIT: usize = 8;

/// `variants(source, name)`: `(family, new_source)` pairs, one with every pair then one per pair, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if super::pattern_repairs::re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    // groups: 1 head, 2 temp, 3 var, 4 op
    let pair = re_m(&format!(
        r"(?:(?<=[;{{}}])|^)([ \t]*)({IDENT})\s*=\s*({IDENT})\s*;\s*\3\s*=\s*(?:\2\s*([+-])\s*1|1\s*\+\s*\2)[uU]?\s*;"
    ));
    let sites: Vec<Vec<Option<usize>>> = finditer(&pair, &part.clean, part.opening, part.end)
        .into_iter()
        .filter(|h| group(&part.clean, h, 2) != group(&part.clean, h, 3) && h[0].unwrap() > part.opening)
        .collect();
    if sites.is_empty() {
        return vec![];
    }
    let build = |chosen: &[&Vec<Option<usize>>]| -> Text {
        let edits: Vec<_> = chosen
            .iter()
            .map(|h| {
                let t: String = group(&part.clean, h, 2).iter().collect();
                let v: String = group(&part.clean, h, 3).iter().collect();
                let dec = h[8].is_some() && group(&part.clean, h, 4) == ['-'];
                (span(h, 2).0, h[1].unwrap(), cs(&format!("{t} = {v}{};", if dec { "--" } else { "++" })))
            })
            .collect();
        edit(source, &edits)
    };
    let mut groups: Vec<Vec<&Vec<Option<usize>>>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    groups.extend(sites.iter().map(|s| vec![s]));
    let mut results: Vec<(String, Text)> = vec![];
    for chosen in &groups {
        let text = build(chosen);
        if text != source && !results.iter().any(|(_, t)| *t == text) {
            results.push((FAMILY.to_string(), text));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "postinc_copy_merge.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
