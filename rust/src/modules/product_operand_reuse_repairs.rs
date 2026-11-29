//! product_operand_reuse_repairs.py: `g = A * B;` with one compound factor, staged through a declared scalar local that
//! the function assigns later (`h = A; g = h * B;`). Complete for every argument.
use super::csource::{blank, find};
use super::global_pointer_run_repairs::{blocks, statements};
use super::pattern_repairs::{close_paren, finditer, group, re, re_m, slice, slice_from};
use super::cs;
use super::wave3_m_util::strip;
use crate::scan::py_isalnum;

type Text = Vec<char>;
const FAMILY: &str = "product_operand_reuse";
const IDENT: &str = r"[A-Za-z_]\w*";

fn statement() -> crate::pyre::Regex {
    re(&format!(r"(?P<dest>{IDENT})\s*=(?!=)\s*(?P<value>[^;{{}}=]+?)\s*;"))
}

fn scalar() -> crate::pyre::Regex {
    re_m(&format!(
        r"^[ \t]*(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:long|int|short|char|u8|s8|u16|s16|u32|s32)\s+({IDENT})\s*;"
    ))
}

/// `_binary_operators(value)`: (position, operator) of each top-level binary operator.
pub fn binary_operators(value: &[char]) -> Vec<(usize, String)> {
    let (mut depth, mut found, mut position) = (0i64, vec![], 0usize);
    let two = ["<<", ">>", "&&", "||", "==", "!=", "<=", ">="];
    while position < value.len() {
        let ch = value[position];
        if ch == '(' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == ']' {
            depth -= 1;
        } else if depth == 0 && "+-*/%&|^<>?:=!".contains(ch) {
            let pair: String = value[position..(position + 2).min(value.len())].iter().collect();
            let operator = if two.contains(&pair.as_str()) { pair } else { ch.to_string() };
            let before = crate::modules::pattern_repairs::rstrip(&value[..position]);
            if let Some(&l) = before.last() {
                if l == ')' || l == ']' || py_isalnum(l) || l == '_' {
                    found.push((position, operator.clone()));
                }
            }
            position += operator.chars().count() - 1;
        }
        position += 1;
    }
    found
}

pub fn strip_side(side: &[char]) -> Vec<char> {
    let mut side = strip(side).to_vec();
    while side.first() == Some(&'(') && close_paren(&side, 0) == Some(side.len()) {
        side = strip(&side[1..side.len() - 1]).to_vec();
    }
    side
}

pub fn compound(side: &[char]) -> bool {
    !binary_operators(&strip_side(side)).is_empty()
}

fn product(value: &[char]) -> Option<(Text, Text)> {
    let found = binary_operators(value);
    if found.len() != 1 || found[0].1 != "*" {
        return None;
    }
    let p = found[0].0;
    Some((strip(&value[..p]).to_vec(), strip(&value[p + 1..]).to_vec()))
}

fn st(t: &[char]) -> String {
    t.iter().collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = crate::modules::pattern_repairs::close(&clean, opening, '{', '}') else { return vec![] };
    let scalar = scalar();
    let locals: Vec<Text> = finditer(&scalar, &clean[opening..end], 0, end - opening).iter().map(|m| group(&clean[opening..end], m, 1).to_vec()).collect();
    let stmt = statement();
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<usize> = vec![];
    for (first, last) in blocks(&clean, opening, end) {
        for (start, stop) in statements(&clean, first, last) {
            let Some(hit) = stmt.match_at(&clean[..stop], start).filter(|m| m[1] == Some(stop)) else { continue };
            if seen.contains(&start) {
                continue;
            }
            seen.push(start);
            let dest = group(&clean, &hit, 1);
            let value = group(&clean, &hit, 2);
            let Some((left, right)) = product(value) else { continue };
            if compound(&left) == compound(&right) {
                continue;
            }
            let after = slice(&clean, stop, end);
            for staged in &locals {
                let s = st(staged);
                let word = re(&format!(r"(?<![\w.>]){s}\b"));
                let before_text = scalar_sub(&scalar, slice(&clean, opening, start));
                if staged == dest || word.search(value, 0).is_some() || word.search(&before_text, 0).is_some() {
                    continue;
                }
                let Some(follow) = word.search(after, 0) else { continue };
                let rest = slice_from(after, follow[1].unwrap());
                if re(r"\s*=(?!=)").match_at(rest, 0).is_none() {
                    continue;
                }
                let Some(assigned) = re(r"\s*=(?!=)\s*([^;]*);").match_at(rest, 0) else { continue };
                if word.search(group(rest, &assigned, 1), 0).is_some() {
                    continue;
                }
                let (factor, other) = if compound(&left) { (&left, &right) } else { (&right, &left) };
                for prod in [format!("{s} * {}", st(other)), format!("{} * {s}", st(other))] {
                    let mut text = source[..start].to_vec();
                    text.extend(cs(&format!("{s} = {}; {} = {prod};", st(factor), st(dest))));
                    text.extend_from_slice(&source[stop..]);
                    let item = (FAMILY.to_string(), text);
                    if !result.contains(&item) {
                        result.push(item);
                    }
                }
            }
        }
    }
    result
}

fn scalar_sub(re: &crate::pyre::Regex, t: &[char]) -> Text {
    crate::modules::csource::sub(re, t, &[])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "product_operand_reuse_repairs.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
