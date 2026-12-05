//! constant_between_division.py: a later constant assignment moved between a call and the division that uses its result.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, re, rstrip, span};
use super::wave3_m_util::find_ch;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "constant_between_division";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|(?:\d+\.\d*|\.\d+|\d+)(?:[eE][-+]?\d+)?)[fFuUlL]*";

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    if re(r"\bvolatile\b").search(&clean[lo..hi.min(clean.len())], 0).is_some() {
        return vec![];
    }
    // `clean.find('{', lo, hi)`: -1 when absent, which `finditer` reads as 0
    let opening = find_ch(&clean, '{', lo, hi).unwrap_or(0);
    let division = re(&format!(r"(?<=[;{{}}])(\s*)({ID})\s*=\s*({NUMBER})\s*/\s*({ID})\s*\("));
    let constant = re(&format!(r"(?<=;)\s*({ID})\s*=\s*{NUMBER}\s*;"));
    let between_stop = re(r"[{}]|\b(?:if|else|for|while|do|switch|case|goto|return)\b|(?<!:):(?!:)");
    let semi = re(r"\s*;");
    let mut out: Vec<(Text, Text)> = vec![];
    for hit in finditer(&division, &clean, opening, hi) {
        let (h0, h1) = span(&hit, 0);
        let Some(end) = close_paren(&clean, h1 - 1) else { continue };
        let Some(tail) = semi.match_at(&clean, end) else { continue };
        let tail_end = tail[1].unwrap();
        let target = group(&clean, &hit, 2);
        let indent = group(&clean, &hit, 1);
        for later in finditer(&constant, &clean, tail_end - 1, hi) {
            let (l0, l1) = span(&later, 0);
            let between = &clean[tail_end..l0];
            if between_stop.search(between, 0).is_some() {
                break;
            }
            let moved = group(&clean, &later, 1);
            let mut hay: Text = between.to_vec();
            hay.extend_from_slice(&clean[h0..tail_end]);
            let esc: String = moved.iter().collect();
            if moved == target || re(&format!(r"\b{esc}\b")).search(&hay, 0).is_some() {
                continue;
            }
            let statement = super::wave3_m_util::strip(&source[l0..l1]).to_vec();
            let call = &source[span(&hit, 4).0..end];
            let numerator = &source[span(&hit, 3).0..span(&hit, 3).1];
            let line: Text = if indent.contains(&'\n') {
                let mut l = vec!['\n'];
                let tail_i = indent.iter().rposition(|&c| c == '\n').unwrap();
                l.extend_from_slice(&indent[tail_i + 1..]);
                l
            } else {
                vec![' ']
            };
            let mut split: Text = indent.to_vec();
            for p in [target, &cs(" = "), call, &cs(";"), &line, &statement, &line, target, &cs(" = "), numerator, &cs(" / "), target, &cs(";")] {
                split.extend_from_slice(p);
            }
            let before = rstrip(&source[tail_end..l0]);
            let mut text: Text = source[..h0].to_vec();
            text.extend_from_slice(&split);
            text.extend_from_slice(before);
            text.extend_from_slice(&source[l1..]);
            out.push((cs(FAMILY), text));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_between_division.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
