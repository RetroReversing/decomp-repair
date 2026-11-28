//! condition_value_local.py: a condition's loaded value repeated in an arm, held in a local set before the `if`.
//! `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, lstrip, re, re_m, rstrip, slice, span};
use super::{cs, rx};

type Text = Vec<char>;
const FAMILY: &str = "condition_value_local";
const LIMIT: usize = 8;
const EFFECT: &str = r"\+\+|--|(?<![=!<>])=(?!=)|(?<![\w.>])(?!sizeof\b)[A-Za-z_]\w*\s*\(";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

/// `_strip(text)`: without outer whitespace and the parentheses around all of it.
fn strip_group(text: &[char]) -> Text {
    let mut text = strip(text);
    while text.first() == Some(&'(') && close(text, 0, '(', ')') == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]);
    }
    text.to_vec()
}

/// `_comparison(condition)`: `(left, operator, literal)` for one comparison against a literal.
fn comparison(condition: &[char]) -> Option<(Text, Text, Text)> {
    let condition = strip_group(condition);
    let (mut depth, mut level) = (0i64, vec![]);
    for &ch in &condition {
        depth += matches!(ch, '(' | '[') as i64;
        depth -= matches!(ch, ')' | ']') as i64;
        level.push(depth);
    }
    let compare = re(r"(?<![<>=!-])(?:<=|>=|==|!=|<(?!<)|>(?!>))");
    let cuts: Vec<_> = compare.find_all(&condition).into_iter().filter(|m| level[m[0].unwrap()] == 0).collect();
    let has = |s: &str| super::pattern_repairs::contains(&condition, s);
    if cuts.len() != 1 || has("&&") || has("||") || has("?") {
        return None;
    }
    let (cs_, ce) = span(&cuts[0], 0);
    let right = &condition[ce..];
    rx(&[&cs(r"(?:\s*-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*)\Z")], 0).match_at(right, 0)?;
    Some((strip(&condition[..cs_]).to_vec(), condition[cs_..ce].to_vec(), strip(right).to_vec()))
}

/// `_key(text)`.
fn key(text: &[char]) -> Text {
    strip_group(text).into_iter().filter(|&c| !crate::scan::py_isspace(c)).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let region = slice(&clean, sp.0, sp.1);
    if re_m(r"^\s*#").search(region, 0).is_some() {
        return vec![];
    }
    let mut fresh = "compared".to_string();
    while re(&format!(r"\b{fresh}\b")).search(&clean, 0).is_some() {
        fresh.push('_');
    }
    let fresh_t = cs(&fresh);
    let effect = re(EFFECT);
    let mut out: Vec<(Text, Text)> = vec![];
    for guard in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let at = sp.0 + guard[0].unwrap();
        let paren = sp.0 + guard[1].unwrap() - 1;
        let paren_end = close(&clean, paren, '(', ')');
        let parts = match paren_end {
            Some(pe) if pe >= 1 => comparison(slice(source, paren + 1, pe - 1)),
            _ => None,
        };
        let Some((left, operator, literal)) = parts else { continue };
        let paren_end = paren_end.unwrap();
        let value = strip_group(&left);
        if effect.search(&value, 0).is_some()
            || re(r"->|\[|\.\s*[A-Za-z_]|(?:^|[(+\-&|^])\s*\*").search(&value, 0).is_none()
        {
            continue;
        }
        let mut arms: Vec<(usize, usize)> = vec![];
        let Some(brace) = re(r"\s*\{").match_at(&clean, paren_end) else { continue };
        let Some(mut end) = close(&clean, brace[1].unwrap() - 1, '{', '}') else { continue };
        arms.push((brace[1].unwrap(), end - 1));
        if let Some(other) = re(r"\s*else\s*\{").match_at(&clean, end) {
            let Some(other_end) = close(&clean, other[1].unwrap() - 1, '{', '}') else { continue };
            arms.push((other[1].unwrap(), other_end - 1));
            end = other_end;
        } else if re(r"\s*else\b").match_at(&clean, end).is_some() {
            continue;
        }
        let first_re = re(r"\s*([^;{}]+?)\s*(?<![=!<>+\-*/&|^])=(?!=)\s*([^;{}]+);");
        for (start, stop) in arms {
            let Some(first) = first_re.match_at(slice(&clean, 0, stop), start) else { continue };
            let (s2, e2) = span(&first, 2);
            if key(&source[s2..e2]) != key(&value) {
                continue;
            }
            let g1 = group(&clean, &first, 1);
            if effect.search(g1, 0).is_some() || re(r"(?:if|while|for|return|switch)\b").match_at(g1, 0).is_some() {
                continue;
            }
            for kind in ["u32", "s32"] {
                let mut body = source[at..paren + 1].to_vec();
                body.extend_from_slice(&fresh_t);
                body.push(' ');
                body.extend_from_slice(&operator);
                body.push(' ');
                body.extend_from_slice(&literal);
                body.extend_from_slice(slice(source, paren_end - 1, s2));
                body.extend_from_slice(&fresh_t);
                body.extend_from_slice(slice(source, e2, end));
                let mut text = source[..at].to_vec();
                text.extend(cs(&format!("{{ {kind} {fresh} = {}; ", st(&value))));
                text.extend(body);
                text.extend(cs(" }"));
                text.extend_from_slice(&source[end.min(source.len())..]);
                let item = (cs(FAMILY), text);
                if !out.contains(&item) {
                    out.push(item);
                }
            }
        }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "condition_value_local.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
