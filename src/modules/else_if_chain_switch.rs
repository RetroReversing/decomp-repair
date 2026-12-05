//! else_if_chain_switch.py: m2c's braceless `else if` chain on one value, with a range arm repeating the default,
//! written as the `switch` it was. Keep-Python domain: `variants` answers `Err` (the Python raises) when a literal
//! has a leading zero (`int(text, 0)`) or does not fit an `i128`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::{grp, strip};
use super::cs;
use crate::pyre::Regex;

type Text = Vec<char>;
type R<T> = Result<T, ()>;

const FAMILY: &str = "else_if_chain_switch";
const LIMIT: usize = 3;
const LABELS: i128 = 4;
const IDENT: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"-?\s*(?:0[xX][0-9a-fA-F]+|\d+)";

fn head() -> Regex {
    re(&format!(r"(?<![\w])if\s*\(\s*({IDENT})\s*(==|<)\s*({NUMBER})[uUlL]*\s*\)"))
}

fn number(t: &[char]) -> R<i128> {
    let t: Text = t.iter().copied().filter(|&c| !crate::scan::py_isspace(c)).collect();
    let (neg, rest) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, &t[..]) };
    let v = super::wave3_m_util::int0(rest)?.ok_or(())?;
    let v = i128::try_from(v).map_err(|_| ())?;
    Ok(if neg { -v } else { v })
}

type Span = (usize, usize);

fn is_ws(c: char) -> bool {
    " \t\r\n".contains(c)
}

fn statement(clean: &[char], mut start: usize) -> Option<Span> {
    while start < clean.len() && is_ws(clean[start]) {
        start += 1;
    }
    if start >= clean.len() {
        return None;
    }
    if clean[start] == '{' {
        let end = close(clean, start, '{', '}')?;
        return Some((start, end));
    }
    let stop = (start..clean.len()).find(|&i| clean[i] == ';')?;
    if re(r"[{}]|\bif\b|\belse\b").search(slice(clean, start, stop), 0).is_some() {
        return None;
    }
    Some((start, stop + 1))
}

type Arm = (Text, i128, Span);

fn chain(clean: &[char], start: usize) -> R<Option<(Text, Vec<Arm>, Span)>> {
    let hd = head();
    let (mut arms, mut pos, mut variable): (Vec<Arm>, usize, Option<Text>) = (vec![], start, None);
    loop {
        let Some(h) = hd.match_at(clean, pos) else { return Ok(None) };
        let var = grp(clean, &h, 1).unwrap().to_vec();
        if variable.as_ref().is_some_and(|v| *v != var) {
            return Ok(None);
        }
        variable = Some(var);
        let Some(body) = statement(clean, h[1].unwrap()) else { return Ok(None) };
        arms.push((grp(clean, &h, 2).unwrap().to_vec(), number(grp(clean, &h, 3).unwrap())?, body));
        let mut tail = body.1;
        while tail < clean.len() && is_ws(clean[tail]) {
            tail += 1;
        }
        let else_ = cs("else");
        if !(clean.len() >= tail + 4 && clean[tail..tail + 4] == else_[..]) {
            return Ok(None);
        }
        let nxt = clean.get(tail + 4).copied().unwrap_or(' ');
        if re(r"\w").match_at(&[nxt], 0).is_some() {
            return Ok(None);
        }
        let mut after = tail + 4;
        while after < clean.len() && is_ws(clean[after]) {
            after += 1;
        }
        if hd.match_at(clean, after).is_some() {
            pos = after;
            continue;
        }
        return Ok(statement(clean, after).map(|d| (variable.unwrap(), arms, d)));
    }
}

fn flat(t: &[char]) -> Text {
    let mut out: Text = vec![];
    let mut gap = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            gap = true;
        } else {
            if gap && !out.is_empty() {
                out.push(' ');
            }
            gap = false;
            out.push(c);
        }
    }
    out
}

fn arm_text(source: &[char], indent: &str, label: &str, body: Span) -> String {
    let code: String = strip(slice(source, body.0, body.1)).iter().collect();
    format!("{indent}  {label}\n{indent}    {code}\n{indent}    break;\n")
}

fn hex_signed(v: i128) -> String {
    if v < 0 { format!("-{:#x}", -v) } else { format!("{:#x}", v) }
}

#[allow(clippy::too_many_arguments)]
fn build(source: &[char], variable: &[char], cases: &[(i128, Span)], labels: &[i128], default: Span, indent: &str, first: bool) -> Text {
    let default_label: String = labels.iter().map(|v| format!("case {v}:\n{indent}  ")).collect();
    let lines: String = cases
        .iter()
        .map(|(value, body)| arm_text(source, indent, &if value.abs() > 9 { format!("case {}:", hex_signed(*value)) } else { format!("case {value}:") }, *body))
        .collect();
    let d: String = strip(slice(source, default.0, default.1)).iter().collect();
    let fallback = format!("{indent}  {default_label}default:\n{indent}    {d}\n{indent}    break;\n");
    let v: String = variable.iter().collect();
    let body = if first { format!("{fallback}{lines}") } else { format!("{lines}{fallback}") };
    cs(&format!("switch ({v})\n{indent}{{\n{body}{indent}}}"))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> R<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Ok(vec![]) };
    let clean = blank(source);
    let mut out: Vec<Text> = vec![];
    let hd = head();
    for hit in finditer(&hd, &clean, span.0, span.1) {
        let hs = hit[0].unwrap();
        let before = super::wave3_m_util::rstrip(slice(&clean, span.0.max(hs.saturating_sub(8)), hs));
        if before.ends_with(&cs("else")) || grp(&clean, &hit, 2).unwrap() != &cs("==")[..] {
            continue;
        }
        let Some((variable, arms, default)) = chain(&clean, hs)? else { continue };
        let end = default.1;
        let mut text: Text = vec![];
        for (k, (_, _, (a, b))) in arms.iter().enumerate() {
            if k > 0 {
                text.push(' ');
            }
            text.extend_from_slice(slice(source, *a, *b));
        }
        text.extend_from_slice(slice(source, default.0, default.1));
        if re(r"\b(?:break|continue|goto|case|default|switch)\b").search(&text, 0).is_some() {
            continue;
        }
        let ranges: Vec<(usize, &Arm)> = arms.iter().enumerate().filter(|(_, a)| a.0 == cs("<")).collect();
        let exact: Vec<(i128, Span, usize)> = arms.iter().enumerate().filter(|(_, a)| a.0 == cs("==")).map(|(i, a)| (a.1, a.2, i)).collect();
        let mut vals: Vec<i128> = exact.iter().map(|e| e.0).collect();
        vals.sort();
        vals.dedup();
        if ranges.len() != 1 || exact.len() < 2 || vals.len() != exact.len() {
            continue;
        }
        let (range_index, (_, limit, range_body)) = (ranges[0].0, ranges[0].1);
        if flat(slice(source, range_body.0, range_body.1)) != flat(slice(source, default.0, default.1)) {
            continue;
        }
        if exact.iter().any(|(value, _, i)| *value < *limit && *i > range_index) {
            continue;
        }
        let line = (0..hs).rev().find(|&i| source[i] == '\n').map_or(0, |i| i + 1);
        let pre = slice(source, line, hs);
        let indent: String = if strip(pre).is_empty() { pre.iter().take_while(|&&c| c == ' ' || c == '\t').collect() } else { String::new() };
        let mut cases: Vec<(i128, Span)> = exact.iter().map(|e| (e.0, e.1)).collect();
        cases.sort();
        let taken: Vec<i128> = cases.iter().map(|c| c.0).collect();
        let mut labels: Vec<i128> = (0..(*limit).min(LABELS)).filter(|v| !taken.contains(v)).collect();
        if *limit <= 0 || *limit > LABELS + 1 {
            labels.clear();
        }
        let plans: Vec<(bool, bool)> = if !labels.is_empty() { vec![(true, true), (true, false), (false, false)] } else { vec![(false, true), (false, false)] };
        for (with_labels, first) in plans {
            let built = build(source, &variable, &cases, if with_labels { &labels } else { &[] }, default, &indent, first);
            let mut t = source[..hs].to_vec();
            t.extend(built);
            t.extend_from_slice(&source[end.min(source.len())..]);
            out.push(t);
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    Ok(seen.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_if_chain_switch.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Ok(r) => list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(()) => "ni".to_string(),
        }),
        _ => None,
    }
}
