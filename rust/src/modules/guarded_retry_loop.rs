//! guarded_retry_loop.py: m2c's guarded retry loop, written as the `while` the game had. Complete for every argument.
use super::cs;
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::{close, re};
use super::wave3_m_util::{finditer, fullmatch, grp, sub};
use crate::pyre::{DOTALL, MULTILINE};

type Text = Vec<char>;
const FAMILY: &str = "guarded_retry_loop";
const LIMIT: usize = 4;

fn t(x: &[char]) -> String { x.iter().collect() }
fn cat(parts: &[&[char]]) -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() }

/// `_reading(text)`: the sorted operand tokens of a test, `& 0xFF` / `& 0xFFFF` dropped.
fn reading(text: &[char]) -> Vec<Text> {
    let text = sub(&re(r"&\s*0[xX](?:FF|ff){1,2}\b"), &[], text, 0);
    let mut v: Vec<Text> = re(r"\w+|[^\w\s()+]").find_all(&text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    v.sort();
    v
}

/// `variants(source, name)`: one `guarded_retry_loop` child per loop, at most 4.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[span.0.min(clean.len())..span.1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let head_re = crate::modules::rx(&[&cs(r"^([ \t]*)if \(([^\n{}]+?) == 0\) \{\s*([A-Za-z_]\w*) = 1;\s*(\w+):\s*if \(\3 != (\w+)\) \{")], MULTILINE);
    let body_re = cs(r"(.*?)\bif \(([^\n{}]+?) != 0\) \{\s*goto (\w+);\s*\}\s*goto (\w+);\s*");
    let mut result: Vec<(Text, Text)> = vec![];
    for head in finditer(&head_re, &clean, opening + 1, end) {
        let hs = head[0].unwrap();
        let (indent, first_span, n, lp, limit) = (grp(&clean, &head, 1).unwrap(), (head[4].unwrap(), head[5].unwrap()), grp(&clean, &head, 3).unwrap(), grp(&clean, &head, 4).unwrap(), grp(&clean, &head, 5).unwrap());
        let Some(outer) = clean[hs..].iter().position(|&c| c == '{').map(|p| p + hs) else { continue };
        let inner = head[1].unwrap() - 1;
        let (Some(outer_end), Some(inner_end)) = (close(&clean, outer, '{', '}').filter(|&e| e != 0), close(&clean, inner, '{', '}').filter(|&e| e != 0)) else { continue };
        let slice_body: &[char] = &clean[(inner + 1).min(clean.len())..(inner_end - 1).max(inner + 1).min(clean.len())];
        let Some(body) = fullmatch(&[&body_re], DOTALL, slice_body) else { continue };
        let out_name = grp(slice_body, &body, 3).unwrap();
        if grp(slice_body, &body, 4).unwrap() != lp || reading(grp(&clean, &head, 2).unwrap()) != reading(grp(slice_body, &body, 2).unwrap()) { continue }
        let tail_raw: &[char] = if outer_end >= 1 && inner_end <= outer_end - 1 { &source[inner_end..outer_end - 1] } else { &[] };
        let tail = strip(tail_raw).to_vec();
        let label = re(&format!(r"\s*{}:[ \t]*(?:;)?", t(out_name))).match_at(&clean, outer_end);
        let Some(label) = label else { continue };
        let region: &[char] = if inner_end <= outer_end - 1 { &clean[inner_end..outer_end - 1] } else { &[] };
        if !re(r"\breturn\b[^;{}]*;\s*\Z").search(region, 0).is_some() { continue }
        let nn = t(n);
        let steps_full = &source[inner + 1..inner + 1 + body[3].unwrap()];
        let step = re(&format!(r"[ \t]*(?<![\w.>]){nn}(?:\s*\+=\s*1|\+\+)\s*;[ \t]*\n?"));
        if step.find_all(steps_full).len() != 1 { continue }
        let steps = sub(&step, &[], steps_full, 0);
        let rest = cat(&[&steps, &tail, &clean[outer_end..end]]);
        if !re(&format!(r"(?<![\w.>]){nn}\b")).find_all(&rest).is_empty() { continue }
        let region = &clean[opening..end];
        if re(&format!(r"\bgoto\s+{}\b", t(lp))).find_all(region).len() != 1 { continue }
        let keep = re(&format!(r"\bgoto\s+{}\b", t(out_name))).find_all(region).len() > 1;
        let pad = t(indent);
        let lines_of = |x: &[char]| -> Vec<String> {
            splitlines(strip(x)).into_iter().map(|l| t(strip(l))).filter(|l| !l.is_empty()).collect()
        };
        let moved = lines_of(&steps);
        let ending = lines_of(&tail);
        let first = t(&source[first_span.0..first_span.1]);
        let mut lines: Vec<String> = vec![format!("{pad}{nn} = 0;"), format!("{pad}while ({first} == 0) {{"), format!("{pad}    if (++{nn} == {}) {{", t(limit))];
        lines.extend(ending.iter().map(|l| format!("{pad}        {l}")));
        lines.push(format!("{pad}    }}"));
        lines.extend(moved.iter().map(|l| format!("{pad}    {l}")));
        lines.push(format!("{pad}}}"));
        if keep { lines.push(format!("{}:;", t(out_name))) }
        let text = cat(&[&source[..hs], &cs(&lines.join("\n")), &source[label[1].unwrap()..]]);
        result.push((cs(FAMILY), text));
        if result.len() >= LIMIT { break }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_retry_loop.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
