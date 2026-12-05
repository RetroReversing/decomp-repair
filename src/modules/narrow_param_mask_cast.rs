//! narrow_param_mask_cast.py: a narrow signed parameter masked with `& 0xFFFF` / `& 0xFF`, written as the unsigned cast.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{group, re, slice};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;

const FAMILY: &str = "narrow_param_mask_cast";
const IDENT: &str = r"[A-Za-z_]\w*";
const SIGNED16: &str = r"(?:s16|short|signed\s+short(?:\s+int)?)";
const SIGNED8: &str = r"(?:s8|signed\s+char)";

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `_parameters(clean, opening)`: `(name, bit width)` for the signed narrow parameters, in dict order. `None` when the head
/// has no `(`/`)` (Python then slices from the end): keep the Python.
fn parameters(clean: &[char], opening: usize) -> Option<Vec<(Text, u32)>> {
    let head = &clean[..opening];
    let close = head.iter().rposition(|&c| c == ')')?;
    let start = head[..close + 1].iter().rposition(|&c| c == '(')?;
    let one = re(&format!(r"\s*({SIGNED16}|{SIGNED8})\s+({IDENT})\s*\Z"));
    let wide = re(&format!(r"{SIGNED16}\Z"));
    let mut found: Vec<(Text, u32)> = vec![];
    if start + 1 > close {
        return Some(found);
    }
    for part in head[start + 1..close].split(|&c| c == ',') {
        if let Some(hit) = one.match_at(part, 0) {
            let w = if wide.match_at(group(part, &hit, 1), 0).is_some() { 16 } else { 8 };
            let n = group(part, &hit, 2).to_vec();
            match found.iter_mut().find(|(k, _)| *k == n) {
                Some(e) => e.1 = w,
                None => found.push((n, w)),
            }
        }
    }
    Some(found)
}

fn sites(body: &[char], base: usize, name: &[char], literal: &str) -> Vec<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    let number: String = escape(&chars(literal)).iter().collect();
    let tail = &literal[2..];
    let p = rx(
        &[&cs(&format!(r"(?<![\w.>\]])({n})\s*&\s*{number}\b(?!\s*[\w(])|(?<![\w])0x{tail}\s*&\s*({n})\b"))],
        IGNORECASE,
    );
    p.find_all(body).iter().map(|m| (base + m[0].unwrap(), base + m[1].unwrap())).collect()
}

/// `variants(source, name)`; `None` for a head without parentheses (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let params = parameters(&part.clean, part.opening)?;
    if params.is_empty() {
        return Some(vec![]);
    }
    let body = slice(&part.clean, part.opening, part.end);
    type Site = (usize, usize, Text, &'static str);
    let (mut halves, mut bytes): (Vec<Site>, Vec<Site>) = (vec![], vec![]);
    for (param, width) in &params {
        if *width == 16 {
            halves.extend(sites(body, part.opening, param, "0xFFFF").into_iter().map(|(a, b)| (a, b, param.clone(), "u16")));
        }
        bytes.extend(sites(body, part.opening, param, "0xFF").into_iter().map(|(a, b)| (a, b, param.clone(), "u8")));
    }
    let mut both = halves.clone();
    both.extend(bytes.clone());
    let mut out: Vec<(String, Text)> = vec![];
    for group in [halves, bytes, both] {
        if group.is_empty() {
            continue;
        }
        let edits: Vec<(usize, usize, Text)> = group
            .iter()
            .map(|(a, b, p, cast)| {
                let mut r = chars(&format!("({cast}) "));
                r.extend_from_slice(p);
                (*a, *b, r)
            })
            .collect();
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_param_mask_cast.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}
