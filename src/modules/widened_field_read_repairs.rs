//! widened_field_read_repairs.py: a halfword field m2c read narrowly, cast to int and compared, read as the word it is.
//! Complete for every argument (the argument split is the pure-Python one; the Cython kernel gives the same answers).
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, re, slice, slice_from};
use super::wave3_m_util::{fullmatch, grp, span};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "widened_field_read";
const LIMIT: usize = 8;

/// `_python_split(text)`: pieces at the top-level commas.
fn split(text: &[char]) -> Vec<Text> {
    let (mut pieces, mut depth, mut start): (Vec<Text>, i64, usize) = (vec![], 0, 0);
    for (i, &c) in text.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64 - (c == ')' || c == ']') as i64;
        if c == ',' && depth == 0 {
            pieces.push(text[start..i].to_vec());
            start = i + 1;
        }
    }
    pieces.push(text[start..].to_vec());
    pieces
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let cast = re(r"\(\s*(?P<cast>s32|u32|int|unsigned\s+int)\s*\)\s*M2C_FIELD\s*\(");
    let after = re(r"\s*(?:==|!=|<=|>=|<|>|&(?!&)|\|(?!\|))");
    let half = cs(r"\s*([su]16)\s*\*\s*");
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&cast, &clean, sp.0, sp.1) {
        let opening = hit[1].unwrap() - 1;
        let Some(closing) = close_paren(&clean, opening) else { continue };
        if after.match_at(slice(&clean, closing, closing + 8), 0).is_none() {
            continue;
        }
        let arguments = split(slice(&clean, opening + 1, closing - 1));
        if arguments.len() != 3 || fullmatch(&[&half], 0, &arguments[1]).is_none() {
            continue;
        }
        let c = grp(&clean, &hit, 1).unwrap();
        let word = if c == ['s', '3', '2'] || c == ['i', 'n', 't'] { "s32" } else { "u32" };
        let mut text: Text = source[..span(&hit, 0).0].to_vec();
        text.extend(cs("M2C_FIELD("));
        text.extend_from_slice(&arguments[0]);
        text.extend(cs(&format!(", {word} *,")));
        text.extend_from_slice(&arguments[2]);
        text.push(')');
        text.extend_from_slice(slice_from(source, closing));
        result.push((cs(FAMILY), text));
        if result.len() == LIMIT {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "widened_field_read_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
