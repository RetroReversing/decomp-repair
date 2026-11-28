//! shifted_factor_product.py: `a * 2 * b` written as the shift the target has, `(a << 1) * b`.
//! Complete for every argument; where the Python raises (a literal `integer` cannot read) the answer is `ni`.
use super::added_term_halfword::opening;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice};
use super::cs;

type Text = Vec<char>;

const FAMILY: &str = "shifted_factor_product";
const LIMIT: usize = 6;

/// `_operand_start(clean, end, floor)`: where the primary expression ending at `end` starts, else `None`.
fn operand_start(clean: &[char], end: usize, floor: usize) -> Option<usize> {
    let mut text = rstrip(slice(clean, floor, end)).to_vec();
    let tail = re(&format!(r"(?:{IDENT}|[\])])$"));
    let kw = re(r"\b(?:return|sizeof)$");
    let sub = re(r"\[[^\[\]]*\]$");
    while text.last().is_some_and(|&c| c == ')' || c == ']') {
        let op = if *text.last().unwrap() == ')' {
            opening(&text, text.len() - 1)
        } else {
            sub.search(&text, 0).map(|m| m[0].unwrap())
        };
        let op = op?;
        let before = rstrip(&text[..op]).to_vec();
        if tail.search(&before, 0).is_none() || kw.search(&before, 0).is_some() {
            return Some(floor + op);
        }
        text = before;
    }
    let word = re(&format!(r"{IDENT}(?:\s*(?:\.|->)\s*{IDENT})*$")).search(&text, 0)?;
    Some(floor + word[0].unwrap())
}

/// `variants(source, name)`; `None` when the Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if part.body().iter().filter(|&&c| c == '*').count() < 2 { return Some(vec![]); }
    let product = re(&format!(r"(?<!\*)\*\s*({NUMBER})\s*(?=\*(?!=))"));
    let mut out = vec![];
    for hit in finditer(&product, &part.clean, part.opening, part.end) {
        let value = integer(group(&part.clean, &hit, 1))?;
        if value < 2 || value & (value - 1) != 0 { continue; }
        let Some(start) = operand_start(&part.clean, hit[0].unwrap(), part.opening + 1) else { continue };
        let operand = rstrip(slice(source, start, hit[0].unwrap()));
        let mut shifted = cs("(");
        shifted.extend_from_slice(operand);
        shifted.extend(format!(" << {}) ", 127 - value.leading_zeros() as usize).chars());
        out.push((cs(FAMILY), edit(source, &[(start, hit[1].unwrap(), shifted)])));
        if out.len() >= LIMIT { break; }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shifted_factor_product.variants" => {
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
