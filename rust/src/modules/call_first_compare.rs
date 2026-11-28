//! call_first_compare.py: a comparison written with the call on the right, swapped so the call comes first.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close_paren, re, slice, Edit};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "call_first_compare";
const LIMIT: usize = 6;

fn flip(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => ">", ">" => "<", "<=" => ">=", ">=" => "<=", "==" => "==", "!=" => "!=",
        _ => return None,
    })
}

fn call_re() -> Regex {
    re(r"(?<![\w.>])(?!(?:if|while|for|switch|sizeof|return|M2C_\w+)\b)[A-Za-z_]\w*\s*\(")
}

/// `_top_level(condition)`: `(operator, position)` of the only depth-0 comparison, `None` otherwise.
pub fn top_level(condition: &[char]) -> Option<(String, usize)> {
    let token = rx(&[&cs(r"[(\[]|[)\]]|<<|>>|<=|>=|==|!=|&&|\|\||[<>?:,;]|(?<![=!<>])=(?!=)")], 0);
    let (mut depth, mut found) = (0i64, None);
    for m in token.find_all(condition) {
        let t: String = condition[m[0].unwrap()..m[1].unwrap()].iter().collect();
        match t.as_str() {
            "(" | "[" => depth += 1,
            ")" | "]" => depth -= 1,
            _ if depth == 0 => {
                if flip(&t).is_some() {
                    if found.is_some() {
                        return None;
                    }
                    found = Some((t, m[0].unwrap()));
                } else if ["&&", "||", "?", ":", ",", ";", "="].contains(&t.as_str()) {
                    return None;
                }
            }
            _ => {}
        }
    }
    found
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (call, effect) = (call_re(), re(r"(?<![=!<>])=(?!=)|\+\+|--"));
    let mut out: Vec<Text> = vec![];
    for m in re(r"\bif\s*\(").find_all(&part.clean[part.opening..part.end]) {
        let start = part.opening + m[1].unwrap() - 1;
        let Some(end) = close_paren(&part.clean, start) else { continue };
        let inner = slice(&part.clean, start + 1, end - 1);
        let Some((op, at)) = top_level(inner) else { continue };
        let (left, right) = (&inner[..at], &inner[at + op.chars().count()..]);
        let (l, r) = (super::csource::strip(left), super::csource::strip(right));
        if call.search(left, 0).is_some() || effect.search(left, 0).is_some() || call.search(right, 0).is_none() || l.is_empty() || r.is_empty() {
            continue;
        }
        let mut swapped = r.to_vec();
        swapped.push(' ');
        swapped.extend(cs(flip(&op).unwrap()));
        swapped.push(' ');
        swapped.extend_from_slice(l);
        let e: Edit = (start + 1, end - 1, swapped);
        let c = edit(source, &[e]);
        if !out.contains(&c) {
            out.push(c);
        }
    }
    out.into_iter().filter(|c| c != source).take(LIMIT).map(|c| (cs(FAMILY), c)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "call_first_compare.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
