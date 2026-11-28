//! irregular_case_repairs.py: an empty `case K: break;` that m2c invented for a switch, dropped (only in switches
//! without a `default`).
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, re, rstrip, slice, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "irregular_case";

/// `variants(source, name)`: `[(family, new_source)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let switch = re(r"\bswitch\s*\(");
    let empty_case = re(r"[ \t]*\bcase\s+[^:;{}]+?:(?:[ \t]*/\*[^*]*\*/)?\s*break\s*;[ \t]*(?:/\*[^*]*\*/)?[ \t]*\n?");
    let default = re(r"\bdefault\s*:");
    let ends = re(r"\b(?:break|continue)\s*;$|\b(?:return|goto)\b[^;{}]*;$");
    let mut result: Vec<(String, Text)> = vec![];
    for sw in finditer(&switch, &clean, sp.0, sp.1) {
        let Some(paren_end) = close(&clean, sw[1].unwrap() - 1, '(', ')') else { continue };
        // clean.find('{', paren_end, span[1])
        let hi = sp.1.min(clean.len());
        let Some(opening) = (paren_end..hi).find(|&i| clean[i] == '{') else { continue };
        if !strip(slice(&clean, paren_end, opening)).is_empty() {
            continue;
        }
        let Some(end) = close(&clean, opening, '{', '}') else { continue };
        if default.search(slice(&clean, opening, end), 0).is_some() {
            continue;
        }
        let mut found: Vec<(usize, usize)> = vec![];
        for m in finditer(&empty_case, &clean, opening + 1, end) {
            let before = rstrip(slice(&clean, opening + 1, m[0].unwrap()));
            if !before.is_empty() && ends.search(before, 0).is_none() {
                continue;
            }
            found.push(span(&m, 0));
        }
        if found.is_empty() || found.len() > 4 {
            continue;
        }
        let mut choices: Vec<Vec<(usize, usize)>> = found.iter().map(|&m| vec![m]).collect();
        if found.len() > 1 {
            choices.push(found.clone());
        }
        for chosen in choices {
            let mut text = source.to_vec();
            let mut ordered = chosen.clone();
            ordered.sort_by(|a, b| b.0.cmp(&a.0));
            for (s, e) in ordered {
                let mut t = slice(&text, 0, s).to_vec();
                t.extend_from_slice(super::pattern_repairs::slice_from(&text, e));
                text = t;
            }
            if text != source && !result.iter().any(|(_, t)| *t == text) {
                result.push((FAMILY.to_string(), text));
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "irregular_case_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
