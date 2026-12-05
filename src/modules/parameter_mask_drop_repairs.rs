//! parameter_mask_drop_repairs.py: m2c's masks on a word parameter the game used whole, dropped per parameter and
//! width when the target has fewer `andi` of that width than the C has masks.
use super::csource::{blank, find, find_char};
use super::pattern_repairs::{close, group, re, slice_from, span};
use super::{cs, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "parameter_mask_drop";
/// `IDENT`.
pub const IDENT: &str = r"[A-Za-z_]\w*";

fn re_i(p: &str) -> crate::pyre::Regex {
    rx(&[&cs(p)], IGNORECASE)
}

/// `variants(source, name, asm)`: `(family, new_source)` pairs, at most 4.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let o = find_char(&clean[..sp.1.min(clean.len())], '{', sp.0);
    if o < 0 {
        return vec![];
    }
    let opening = o as usize;
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let header = &clean[sp.0..opening];
    let params: Vec<Text> = re(&format!(r"\b(?:s32|u32|int|unsigned int|unsigned)\s+({IDENT})\s*[,)]"))
        .find_all(header)
        .iter()
        .map(|m| group(header, m, 1).to_vec())
        .collect();
    let mut result = vec![];
    let region = &clean[opening..end.min(clean.len())];
    for param in &params {
        let p: String = param.iter().collect();
        for mask in ["0xFFFF", "0xFF"] {
            let uses = re_i(&format!(r"\(\s*{p}\s*&\s*{mask}\s*\)")).find_all(region);
            if uses.is_empty() {
                continue;
            }
            let target = re_i(&format!(r"\bandi\s+\$\w+\s*,\s*\$\w+\s*,\s*{mask}\b")).find_all(asm).len();
            if target >= uses.len() {
                continue;
            }
            let mut text: Text = source.to_vec();
            for m in uses.iter().rev() {
                let (a, b) = span(m, 0);
                let mut t: Text = text[..(opening + a).min(text.len())].to_vec();
                t.extend_from_slice(param);
                t.extend_from_slice(slice_from(&text, opening + b));
                text = t;
            }
            result.push((FAMILY.to_string(), text));
        }
    }
    result.truncate(4);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_mask_drop_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
