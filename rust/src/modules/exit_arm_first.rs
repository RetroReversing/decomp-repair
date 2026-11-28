//! exit_arm_first.py: a two-arm test whose short arm only stores a constant, written with that arm first.
//! `if (C) { V = E; } else { W = K; }` (K a literal, E not) becomes `if (!C) { W = K; } else { V = E; }`: one child per
//! test and one with all of them flipped.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT, NUMBER};
use super::pattern_repairs::{close_paren, finditer, group, negate, re, span};

const FAMILY: &str = "exit_arm_first";

type Text = Vec<char>;

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let arm = re(&format!(r"\s*\{{\s*((?:{IDENT})\s*=\s*([^;{{}}]+);)\s*\}}"));
    let else_ = re(r"\s*else\b");
    let number = re(&format!(r"{NUMBER}\Z"));
    let mut found: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (hs, he) = span(&hit, 0);
        let Some(shut) = close_paren(clean, he - 1) else { continue };
        let flipped = match negate(&clean[he..shut - 1]) {
            Some(f) if !f.is_empty() => f,
            _ => continue,
        };
        let Some(then) = arm.match_at(clean, shut) else { continue };
        let Some(other) = else_.match_at(clean, then[1].unwrap()) else { continue };
        let Some(otherwise) = arm.match_at(clean, other[1].unwrap()) else { continue };
        let oe = strip(group(clean, &otherwise, 2));
        let te = strip(group(clean, &then, 2));
        if number.match_at(oe, 0).is_none() || number.match_at(te, 0).is_some() {
            continue;
        }
        let mut text: Text = "if (".chars().collect();
        text.extend_from_slice(&flipped);
        text.extend(") { ".chars());
        text.extend_from_slice(group(clean, &otherwise, 1));
        text.extend(" } else { ".chars());
        text.extend_from_slice(group(clean, &then, 1));
        text.extend(" }".chars());
        found.push((hs, otherwise[1].unwrap(), text));
    }
    let mut out: Vec<(String, Text)> = found.iter().map(|one| (FAMILY.to_string(), edit(source, &[one.clone()]))).collect();
    if found.len() > 1 {
        out.push((FAMILY.to_string(), edit(source, &found)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "exit_arm_first.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}
