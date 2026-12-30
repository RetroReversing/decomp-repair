//! case_pointer_prefetch.py: a pointer member that only a `switch` arm uses, read before the dispatch as the game did.
//! `variants(source, name)`: at most `LIMIT` children.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, group, re, re_m, slice, slice_from, span};
use super::{cs, rx};
use crate::pyre::Regex;

const FAMILY: &str = "case_pointer_prefetch";
const LOCAL: &str = "__repair_prefetch";
const LIMIT: usize = 8;
const I: &str = r"[A-Za-z_]\w*";
const TYPE: &str = r"(?P<type>(?:struct\s+)?\w+\s*\*)\s*\*";
const OFF: &str = r"(?:0x[0-9a-fA-F]+|\d+)";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `SHAPES`: each pattern with the capture index of its `base` and `type` groups.
fn shapes() -> Vec<(Regex, usize, usize)> {
    vec![
        (
            re(&format!(r"\*\s*\(\s*\(\s*{TYPE}\s*\)\s*\(\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*\(?\s*(?P<base>{I})\s*\)?\s*\)\s*\+\s*{OFF}\s*\)\s*\)")),
            2,
            1,
        ),
        (re(&format!(r"\*\s*\(\s*{TYPE}\s*\)\s*\(\s*\(\s*(?:char|u8|s8)\s*\*\s*\)\s*\(?\s*(?P<base>{I})\s*\)?\s*\+\s*{OFF}\s*\)")), 2, 1),
        (re(&format!(r"M2C_FIELD\(\s*(?P<base>{I})\s*,\s*{TYPE}\s*,\s*{OFF}\s*\)")), 1, 2),
    ]
}

fn rfind_between(t: &[char], ch: char, start: usize, end: usize) -> Option<usize> {
    (start..end.min(t.len())).rev().find(|&i| t[i] == ch)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if clean.windows(LOCAL.len()).any(|w| w == cs(LOCAL).as_slice()) {
        return vec![];
    }
    let mut result: Vec<Text> = vec![];
    let switch_re = re_m(r"^[ \t]*switch\s*\(");
    let shapes = shapes();
    let region = slice(&clean, opening, end);
    for switch in finditer(&switch_re, region, 0, region.len()) {
        let start = opening + span(&switch, 0).0;
        let Some(head_end) = close_paren(&clean, opening + span(&switch, 0).1 - 1) else { continue };
        let Some(body) = (head_end..clean.len()).find(|&i| clean[i] == '{') else { continue };
        let Some(body_end) = close(&clean, body, '{', '}') else { continue };
        let mut seen: Vec<Text> = vec![];
        for (shape, base_i, type_i) in &shapes {
            for hit in finditer(shape, &clean, body, body_end) {
                let (hs, he) = span(&hit, 0);
                let expr = source[hs..he].to_vec();
                let base = group(&clean, &hit, *base_i).to_vec();
                let assigned = rx(&[&cs(r"(?<![\w.>])"), &base, &cs(r"\s*(?:=(?!=)|\+\+|--|[-+]=)")], 0);
                if seen.contains(&expr) || assigned.search(slice(&clean, body, body_end), 0).is_some() {
                    continue;
                }
                if re(r"\s*=(?!=)").match_at(slice_from(&clean, he), 0).is_some() {
                    continue;
                }
                // a call earlier in the case may change the field, and C reads it again after one
                let arm = re(r"\b(?:case|default|break)\b|\{");
                let from = finditer(&arm, &clean, body, hs).last().map_or(body, |m| span(m, 0).1);
                let call = re(r"(?<![\w.>])(?!(?:if|while|for|switch|return|sizeof|M2C_\w+)\b)[A-Za-z_]\w*\s*\(");
                if call.search(slice(&clean, from, hs), 0).is_some() {
                    continue;
                }
                seen.push(expr.clone());
                let pointee = strip(group(&clean, &hit, *type_i)).to_vec();
                result.extend(placed(source, &clean, opening, start, (hs, he), &base, &pointee, &expr));
            }
        }
    }
    result.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect()
}

/// `_placed`: the local set right before the `switch`, and one statement earlier.
fn placed(source: &[char], clean: &[char], opening: usize, switch_start: usize, hit: (usize, usize), base: &[char], pointee: &[char], expr: &[char]) -> Vec<Text> {
    let mut places = vec![switch_start];
    let above = rfind_between(clean, '\n', opening, switch_start.saturating_sub(1)).map_or(0, |i| i + 1);
    let line = strip(slice(clean, above, switch_start));
    if line.last() == Some(&';') && re(&format!(r"{I}\s*=(?!=)")).match_at(line, 0).is_some() {
        places.push(above);
    }
    let assigned = rx(&[&cs(r"\b"), base, &cs(r"\s*=(?!=)")], 0);
    let mut out = vec![];
    for place in places {
        if assigned.search(slice(clean, opening, place), 0).is_none() && !is_parameter(clean, opening, base) {
            continue;
        }
        let ind: Text = slice_from(source, switch_start).iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect();
        let local = cs(LOCAL);
        let text = join(&[
            slice(source, 0, place),
            &ind,
            &local,
            &cs(" = "),
            expr,
            &cs(";\n"),
            slice(source, place, hit.0),
            &local,
            slice_from(source, hit.1),
        ]);
        let text = join(&[slice(&text, 0, opening + 1), &cs("\n    "), pointee, &cs(" "), &local, &cs(";"), slice_from(&text, opening + 1)]);
        out.push(text);
    }
    out
}

fn is_parameter(clean: &[char], opening: usize, base: &[char]) -> bool {
    let head = slice(clean, 0, opening);
    let from = match head.iter().rposition(|c| *c == '(') {
        Some(i) => i,
        None => head.len().saturating_sub(1),
    };
    rx(&[&cs(r"\b"), base, &cs(r"\s*(?=[,)])")], 0).search(slice_from(head, from), 0).is_some()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_pointer_prefetch.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::modules::cs;

    #[test]
    fn keeps_a_read_that_follows_a_call() {
        let src = |before: &str| cs(&format!("void f(void *a) {{\n    switch (k) {{\n    case 1:\n        {before}\n        M2C_FIELD(M2C_FIELD(a, s32 **, 8), s16 *, 4) = 1;\n        break;\n    }}\n}}\n"));
        assert!(!variants(&src("x = 1;"), &cs("f")).is_empty());
        assert!(variants(&src("g(a);"), &cs("f")).is_empty());
    }
}
