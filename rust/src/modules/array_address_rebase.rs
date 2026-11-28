//! array_address_rebase.py: a later address-named byte table written as an offset from an earlier one's base.
use super::csource::blank;
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, span, splice};

type Text = Vec<char>;
const FAMILY: &str = "array_address_rebase";
const REACH: usize = 0x1000;
const LIMIT: usize = 40;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

fn count(pattern: &str, t: &[char]) -> usize {
    finditer(&re(pattern), t, 0, t.len()).len()
}

/// `_values(source, clean, part, name)`: the spans of `name` in the body when every use there passes its address on, else empty.
pub fn values(clean: &[char], body: &[char], opening: usize, name: &str) -> Vec<(usize, usize)> {
    let mut spans = vec![];
    let sizeof_tail = re(r"(?<!&)&$|sizeof\s*\($");
    for hit in finditer(&re(&format!(r"(?<![\w.>]){name}\b")), body, 0, body.len()) {
        let (h0, h1) = span(&hit, 0);
        let before = rstrip(&body[..h0]);
        let after = lstrip(&body[h1..]);
        if after.first() == Some(&'[') || before.ends_with(&chars("sizeof")) || sizeof_tail.search(before, 0).is_some() {
            return vec![];
        }
        spans.push((opening + 1 + h0, opening + 1 + h1));
    }
    if count(&format!(r"\b{name}\b"), clean) == spans.len() + 1 {
        spans
    } else {
        vec![]
    }
}

pub type Edits = Vec<(usize, usize, Text)>;

pub fn apply(source: &[char], edits: &Edits) -> Text {
    let mut sorted = edits.clone();
    sorted.sort();
    sorted.reverse();
    splice(source.to_vec(), &sorted)
}

/// `variants(source, name)`: at most `LIMIT` children.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let body = part.body().to_vec();
    if re(r"\b(?:asm|__asm__)\b").search(&body, 0).is_some() {
        return vec![];
    }
    let clean = blank(source);
    let decl = re_m(r"^[ \t]*extern[ \t]+(?:u8|s8|char|unsigned[ \t]+char|signed[ \t]+char)[ \t]+(D_([0-9A-Fa-f]{8}))[ \t]*\[[ \t]*\][ \t]*;");
    let mut arrays: Vec<(usize, Text)> = finditer(&decl, &clean, 0, clean.len())
        .iter()
        .map(|h| {
            let hex: String = group(&clean, h, 2).iter().collect();
            (usize::from_str_radix(&hex, 16).unwrap(), group(&clean, h, 1).to_vec())
        })
        .collect();
    arrays.sort();
    let uses: Vec<(Text, Vec<(usize, usize)>)> = arrays
        .iter()
        .map(|(_, s)| (s.clone(), values(&clean, &body, part.opening, &s.iter().collect::<String>())))
        .collect();
    let uses_of = |s: &Text| uses.iter().find(|(k, _)| k == s).map(|(_, v)| v.clone()).unwrap_or_default();
    let in_body = |s: &Text| re(&format!(r"\b{}\b", s.iter().collect::<String>())).search(&body, 0).is_some();
    let hex = |n: usize| format!("{n:#x}");
    let mut out: Vec<Edits> = vec![];
    for (at, symbol) in &arrays {
        let sym_uses = uses_of(symbol);
        if sym_uses.is_empty() {
            continue;
        }
        let mut near: Vec<(usize, Text)> =
            arrays.iter().filter(|(b_at, base)| *at > *b_at && at - b_at <= REACH && in_body(base)).cloned().collect();
        near.sort();
        near.reverse();
        for (b_at, base) in near {
            out.push(
                sym_uses
                    .iter()
                    .map(|&(s, e)| (s, e, chars(&format!("({} + {})", base.iter().collect::<String>(), hex(at - b_at)))))
                    .collect(),
            );
        }
    }
    if let Some((first_at, first)) = arrays.first() {
        let mut together: Edits = vec![];
        for (at, symbol) in &arrays[1..] {
            if at - first_at <= REACH {
                for (s, e) in uses_of(symbol) {
                    together.push((s, e, chars(&format!("({} + {})", first.iter().collect::<String>(), hex(at - first_at)))));
                }
            }
        }
        if !together.is_empty() && in_body(first) {
            out.push(together);
        }
    }
    let mut children: Vec<Text> = vec![];
    for edits in &out {
        let c = apply(source, edits);
        if !children.contains(&c) {
            children.push(c);
        }
    }
    children.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (FAMILY.to_string(), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "array_address_rebase.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
