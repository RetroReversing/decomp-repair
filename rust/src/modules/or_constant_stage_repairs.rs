//! or_constant_stage_repairs.py: `x = (a | b) | K;` written so the constant joins the low field in a local first.
//! Complete for every argument.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, lstrip, re, re_m, rstrip, slice};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "or_constant_stage";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

/// `_split(inner)`: the last top-level `|` of an expression as stripped halves, or None.
fn split(inner: &[char]) -> Option<(Text, Text)> {
    let mut depth = 0i64;
    let mut cut = None;
    for (at, &c) in inner.iter().enumerate() {
        depth += (c == '(' || c == '[') as i64;
        depth -= (c == ')' || c == ']') as i64;
        // Python's `inner[at - 1:at]` is empty for at == 0 (a slice from -1 to 0).
        let prev_bar = at > 0 && inner[at - 1] == '|';
        let next_bar = inner.get(at + 1) == Some(&'|');
        if c == '|' && depth == 0 && !prev_bar && !next_bar {
            cut = Some(at);
        }
    }
    let cut = cut?;
    Some((lstrip(rstrip(&inner[..cut])).to_vec(), lstrip(rstrip(&inner[cut + 1..])).to_vec()))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let statement = re_m(&format!(
        r"^([ \t]*)([^;=\n]+?)\s*=(?!=)\s*(\([^;]*\))\s*\|\s*({NUMBER})\s*;"
    ));
    let keyword = re(r"\s*(?:if|while|for|return|switch|else|do|case)\b");
    let mut result: Vec<(Text, Text)> = vec![];
    for hit in finditer(&statement, &clean, opening, span.1) {
        let lhs_m = grp(&clean, &hit, 2).unwrap();
        if keyword.match_at(lhs_m, 0).is_some() {
            continue;
        }
        let rhs = grp(&clean, &hit, 3).unwrap();
        if close(rhs, 0, '(', ')') != Some(rhs.len()) {
            continue;
        }
        let Some((left, right)) = split(&rhs[1..rhs.len() - 1]) else { continue };
        if left.is_empty() || right.is_empty() {
            continue;
        }
        let indent = grp(&clean, &hit, 1).unwrap().iter().collect::<String>();
        let lhs: String = rstrip(slice(source, hit[4].unwrap(), hit[5].unwrap())).iter().collect();
        let k: String = grp(&clean, &hit, 4).unwrap().iter().collect();
        let (left, right): (String, String) = (left.iter().collect(), right.iter().collect());
        let block = format!("{indent}{{\n{indent}  u32 __repair_or = {right} | {k};\n{indent}  {lhs} = {left} | __repair_or;\n{indent}}}");
        let mut text = source[..hit[0].unwrap()].to_vec();
        text.extend(block.chars());
        text.extend_from_slice(&source[hit[1].unwrap()..]);
        if !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
        if result.len() >= 3 {
            break;
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_constant_stage_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
