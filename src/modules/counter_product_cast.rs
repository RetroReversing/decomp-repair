//! counter_product_cast.py: a product with a `u16` loop counter written as a `u16` product.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeSet;

type Text = Vec<char>;

const ID: &str = r"[A-Za-z_]\w*";

fn g<'a>(t: &'a [char], c: &[Option<usize>], n: usize) -> &'a [char] {
    &t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()]
}

fn finditer(re: &crate::pyre::Regex, t: &[char], lo: usize, hi: usize) -> Vec<Vec<Option<usize>>> {
    let t = &t[..hi.min(t.len())];
    let (mut out, mut pos, mut adv) = (vec![], lo, false);
    while let Some(c) = re.search_from(t, pos, adv) {
        adv = c[0] == c[1];
        pos = c[1].unwrap();
        out.push(c);
    }
    out
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let u16d = rx(&[&cs(r"^[ \t]*(?:register\s+)?(?:u16|unsigned\s+short)[ \t]+([^;(){}\n]+);")], MULTILINE);
    let idre = rx(&[&cs(ID)], 0);
    let mut names: BTreeSet<Text> = BTreeSet::new();
    for m in finditer(&u16d, &clean, span.0, span.1) {
        for part in g(&clean, &m, 1).split(|&c| c == ',') {
            let first = part.split(|&c| c == '=').next().unwrap();
            let ident = super::csource::strip(first);
            if let Some(f) = idre.match_at(ident, 0) {
                if f[1] == Some(ident.len()) {
                    names.insert(ident.to_vec());
                }
            }
        }
    }
    if names.is_empty() {
        return vec![];
    }
    // sorted(map(re.escape, names))
    let mut escaped: Vec<Text> = names.iter().map(|n| escape(n)).collect();
    escaped.sort();
    let alt: Text = escaped.join(&'|');
    let operand = format!(r"{ID}(?:\s*(?:->|\.)\s*{ID})*");
    let altp = |x: &[char]| x.to_vec();
    let _ = altp;
    let product = rx(
        &[
            &cs(&format!(r"(?<![\w.>])(?:({operand})\s*\*\s*(")),
            &alt,
            &cs(&format!(r")\b|(")),
            &alt,
            &cs(&format!(r")\s*\*\s*({operand}))(?![\w.>(\[])")),
        ],
        0,
    );
    let assign = rx(&[&cs(&format!(r"(?<![\w.>=!<>])({operand})\s*=(?!=)\s*([^;{{}}=]*[^;{{}}=\s])\s*;"))], 0);
    let paren_u16 = rx(&[&cs(r"\(\s*u16\s*\)\s*\($")], 0);
    let lead = rx(&[&cs(r"\(\s*u16\s*\)")], 0);
    let mut out = vec![];
    for stmt in finditer(&assign, &clean, span.0, span.1) {
        let rhs_at = stmt[4].unwrap();
        let rhs = g(&clean, &stmt, 2).to_vec();
        let found: Vec<_> = product
            .find_all(&rhs)
            .into_iter()
            .filter(|m| paren_u16.search(&rhs[..m[0].unwrap()], 0).is_none())
            .collect();
        if found.is_empty() {
            continue;
        }
        for m in &found {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            let text = &rhs[a..b];
            out.push((
                cs("counter_product_cast"),
                cat(&[&source[..rhs_at + a], &cs("(u16)("), text, &cs(")"), &source[rhs_at + b..]]),
            ));
        }
        if lead.match_at(&rhs, 0).is_none() {
            out.push((
                cs("counter_product_cast_sum"),
                cat(&[&source[..rhs_at], &cs("(u16)("), &source[rhs_at..rhs_at + rhs.len()], &cs(")"), &source[rhs_at + rhs.len()..]]),
            ));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_product_cast.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
