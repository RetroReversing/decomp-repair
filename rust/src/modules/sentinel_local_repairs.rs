//! sentinel_local_repairs.py: give a sentinel literal compared with `==`/`!=` in several places a local of its own.
//! Texts are `&[char]`, every index a code-point offset.
use super::integer_repair_support::{edit, view, View, NUMBER};
use super::pattern_repairs::{finditer, py_int, re};
use super::cs;

const SHARED: &str = "sentinel_constant_local";
const SPLIT: &str = "sentinel_constant_split";
const LIMIT: usize = 12;

type Text = Vec<char>;

fn literal() -> String {
    format!(r"(?:\(\s*-\s*{NUMBER}\s*\)|-\s*{NUMBER}|{NUMBER})")
}

/// `_value(text)`; `None` when Python's `int` would not give a value this port holds (an integer beyond 128 bits).
pub fn value(text: &[char]) -> Option<i128> {
    let kept: Text = text.iter().copied().filter(|&c| !(c == '(' || c == ')' || crate::scan::py_isspace(c))).collect();
    let mut end = kept.len();
    while end > 0 && "uUlL".contains(kept[end - 1]) { end -= 1; }
    let kept = &kept[..end];
    let negative = kept.first() == Some(&'-');
    let digits: &[char] = { let mut s = 0; while s < kept.len() && kept[s] == '-' { s += 1; } &kept[s..] };
    let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
    let number = py_int(digits, if hex { 16 } else { 10 })?;
    Some(if negative { -number } else { number })
}

/// `_sites(part)`: `(literal start, literal end, value)` of each comparison against a nonzero literal.
fn sites(part: &View) -> Option<Vec<(usize, usize, i128)>> {
    let lit = literal();
    let compare = re(&format!(r"(==|!=)\s*({lit})(?![\w.])|(?<![\w.)])({lit})\s*(==|!=)"));
    let body = part.body();
    let mut found = vec![];
    for m in finditer(&compare, body, 0, body.len()) {
        let g = if m[4].is_some() { 2 } else { 3 };
        let (s, e) = (m[2 * g].unwrap(), m[2 * g + 1].unwrap());
        let v = value(&body[s..e])?;
        if v == 0 { continue; }
        let base = part.opening + 1;
        found.push((base + s, base + e, v));
    }
    Some(found)
}

fn fresh(source: &[char], stem: &str) -> String {
    let mut index = 0;
    while re(&format!(r"\b{stem}{index}\b")).search(source, 0).is_some() { index += 1; }
    format!("{stem}{index}")
}

/// `variants(source, name, header='')`; outer `None`: a literal Python reads as a bigger integer than 128 bits.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut by_value: Vec<(i128, Vec<(usize, usize, i128)>)> = vec![];
    for site in sites(&part)? {
        match by_value.iter_mut().find(|(v, _)| *v == site.2) {
            Some((_, g)) => g.push(site),
            None => by_value.push((site.2, vec![site])),
        }
    }
    by_value.sort_by_key(|(_, g)| std::cmp::Reverse(g.len()));
    let mut result: Vec<(String, Text)> = vec![];
    let opening = part.opening + 1;
    for (value, group) in &by_value {
        if group.len() < 2 { continue; }
        let stem = if *value < 0 { "sentinel_neg" } else { "sentinel_const" };
        let local = fresh(source, stem);
        let declaration = format!("\n  s32 {local} = {value};");
        let mut edits = vec![(opening, opening, cs(&declaration))];
        edits.extend(group.iter().map(|&(a, b, _)| (a, b, cs(&local))));
        result.push((SHARED.to_string(), edit(source, &edits)));
        let mut ctx = source.to_vec();
        ctx.extend(cs(&declaration));
        let other = fresh(&ctx, stem);
        for index in 0..group.len() {
            if result.len() >= LIMIT { return Some(result); }
            let mut edits = vec![(opening, opening, cs(&format!("{declaration}\n  s32 {other} = {value};")))];
            edits.extend(group.iter().enumerate().map(|(i, &(a, b, _))| (a, b, cs(if i == index { &other } else { &local }))));
            result.push((SPLIT.to_string(), edit(source, &edits)));
        }
    }
    result.truncate(LIMIT);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "sentinel_local_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            None => "ni".to_string(),
        }),
        "sentinel_local_repairs._value" => Some(match value(&text(a[0])) { Some(v) => i(v), None => "ni".to_string() }),
        _ => None,
    }
}
