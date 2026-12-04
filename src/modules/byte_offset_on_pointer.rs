//! byte_offset_on_pointer.py: a byte offset m2c added to a typed pointer, written as the byte access.
//! `variants(source, name)`; `None` where Python raises (`int(times, 0)` on a leading-zero decimal), handed back as `ni`.
use super::csource::{blank, find};
use super::pattern_repairs::{close_paren, finditer, group, re, splice, Edit};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const FAMILY: &str = "byte_offset_on_pointer";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn sizes(base: &str) -> Option<i64> {
    match base {
        "s8" | "u8" | "char" => Some(1),
        "s16" | "u16" => Some(2),
        "s32" | "u32" | "int" | "f32" => Some(4),
        _ => None,
    }
}

/// `_scale(value)`: the byte multiple an offset expression is made with. `Err`: Python raises.
fn scale(value: &[char]) -> Result<Option<i128>, ()> {
    let value = strip(value);
    let pat = cs(&format!(
        r"\(?\s*{ID}\s*(?:\*\s*(0[xX][0-9A-Fa-f]+|\d+)|<<\s*(\d+))\s*\)?"
    ));
    let Some(hit) = fullmatch(&[&pat], 0, value) else { return Ok(None) };
    if hit[2].is_some() {
        let t = group(value, &hit, 1);
        return Ok(Some(match int0(t)? {
            Some(v) => i128::try_from(v).unwrap_or(i128::MAX),
            None => i128::MAX,
        }));
    }
    let n = st(group(value, &hit, 2));
    let shift: u32 = n.trim_start_matches('0').parse().unwrap_or(if n.chars().all(|c| c == '0') { 0 } else { 200 });
    Ok(Some(if shift >= 100 { i128::MAX } else { 1i128 << shift }))
}

/// `_element(kind)`: the type and size of `field[0]`, or `None`.
fn element(kind: &[char]) -> Option<(Text, i64)> {
    let pat = cs(r"\s*(void|s8|u8|char|s16|u16|s32|u32|int|f32)\s*((?:\*\s*)+)$");
    let hit = fullmatch(&[&pat], 0, kind)?;
    let base = group(kind, &hit, 1);
    let stars = group(kind, &hit, 2).iter().filter(|&&c| c == '*').count();
    if stars < 2 {
        return None;
    }
    let left = stars - 2;
    if left > 0 {
        let mut t = base.to_vec();
        t.push(' ');
        t.extend(std::iter::repeat('*').take(left));
        return Some((t, 4));
    }
    let size = sizes(&st(base)).filter(|&s| s != 0)?;
    Some((base.to_vec(), size))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    if !source.windows(9).any(|w| w.iter().collect::<String>() == "M2C_FIELD") {
        return Some(vec![]);
    }
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let body = &clean[s0..s1.min(clean.len())];
    let mut edits: Vec<Edit> = vec![];
    let use_re = re(&format!(r"\*\s*\(\s*({ID})\s*\+\s*(?=M2C_FIELD\s*\()"));
    for hit in finditer(&use_re, &clean, s0, s1) {
        let hs = hit[0].unwrap();
        let opening = hs + clean[hs..].iter().position(|&c| c == '(').unwrap();
        let end = close_paren(&clean, opening);
        let field = hit[1].unwrap();
        let fp = field + clean[field..].iter().position(|&c| c == '(').unwrap();
        let stop = end.and_then(|_| close_paren(&clean, fp));
        let (Some(end), Some(stop)) = (end, stop) else { continue };
        if !strip(super::pattern_repairs::slice(&clean, stop, end - 1)).is_empty() {
            continue;
        }
        let after = &clean[end..];
        if re(r"\s*(?:=(?!=)|(?:[-+*/%&|^]|<<|>>)=|\+\+|--)").match_at(after, 0).is_some() {
            continue;
        }
        let before = super::pattern_repairs::rstrip(&clean[..hs]);
        if before.is_empty()
            || (!"=(!&|,?:{;+-".contains(*before.last().unwrap()) && !before.ends_with(&['r', 'e', 't', 'u', 'r', 'n']))
        {
            continue;
        }
        let inner: Vec<&[char]> = clean[fp + 1..stop - 1].split(|&c| c == ',').collect();
        let elem = if inner.len() >= 3 { element(inner[inner.len() - 2]) } else { None };
        let Some(elem) = elem else { continue };
        let offset = group(&clean, &hit, 1).to_vec();
        let off = st(&offset);
        let values: Vec<Text> = finditer(&re(&format!(r"(?<![\w.>]){off}\s*=(?!=)\s*([^;{{}}]*);")), body, 0, body.len())
            .iter()
            .map(|m| group(body, m, 1).to_vec())
            .collect();
        if values.is_empty() {
            continue;
        }
        let mut differs = false;
        for v in &values {
            if scale(v).ok()? != Some(elem.1 as i128) {
                differs = true;
                break;
            }
        }
        if differs || elem.1 == 1 {
            continue;
        }
        let bump = re(&format!(
            r"(?<![\w.>]){off}\s*(?:[-+*/%&|^]|<<|>>)=|(?:\+\+|--)\s*{off}\b|\b{off}\s*(?:\+\+|--)"
        ));
        if bump.search(body, 0).is_some() {
            continue;
        }
        let mut text: Text = vec!['*', '('];
        text.extend_from_slice(super::wave3_m_util::strip(&elem.0));
        text.extend(" *)(".chars());
        text.extend_from_slice(&offset);
        text.extend(" + (s32)(".chars());
        text.extend_from_slice(&source[field..stop]);
        text.extend("))".chars());
        edits.push((hs, end, text));
    }
    if edits.is_empty() {
        return Some(vec![]);
    }
    edits.reverse();
    Some(vec![(FAMILY.to_string(), splice(source.to_vec(), &edits))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_offset_on_pointer.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
