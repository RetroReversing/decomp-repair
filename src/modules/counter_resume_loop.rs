//! counter_resume_loop.py: a second loop that carries on from the first loop's counter, written as the resumed loop.
//! `variants(source, name)` answers `None` where the Python would raise (a function `_narrowed` cannot relocate).
use super::csource::{blank, decimal_value, find, sub_with};
use super::pattern_repairs::{close, rstrip};
use super::wave3_m_util::{finditer, grp, span};
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "counter_resume_loop";
const IDENT: &str = r"[A-Za-z_]\w*";
const MASK: &str = r"(?:0[xX][fF]{2}(?:[fF]{2})?|255|65535)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn uses(text: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\b")).search(text, 0).is_some()
}
fn writes(text: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>]){name}\s*(?:\+\+|--|(?:[-+*/%&|^]|<<|>>)?=(?!=))|(?:\+\+|--|(?&))\s*{name}\b(?!\s*(?:&|\)\s*[<>]))"))
        .search(text, 0)
        .is_some()
}

fn after_declarations(body: &[char]) -> usize {
    let declaration = re(&format!(
        r"\s*(?!return\b|goto\b)(?:(?:const|volatile|unsigned|signed|struct|union)\s+)*{IDENT}(?:\s+|\s*\*+\s*){IDENT}(?:\s*\[[^\]]*\])?\s*;"
    ));
    let mut at = 0;
    while let Some(hit) = declaration.match_at(body, at) {
        at = hit[1].unwrap();
    }
    at
}

/// `[(source with one loop resumed, counter, mask value, copy)]`.
fn resumed(source: &[char], name: &[char]) -> Vec<(Text, String, u32, String)> {
    let Some(sp) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let head_re = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?:(?P<k>{IDENT})\s*=\s*(?P<i>{IDENT})\s*&\s*(?P<mask>{MASK})\s*;\s*while\s*\(\s*(?P=k)\s*<\s*(?P<limit>[^;()]+?)\s*\)|for\s*\(\s*(?P<fk>{IDENT})\s*=\s*(?P<fi>{IDENT})\s*&\s*(?P<fmask>{MASK})\s*;\s*(?P=fk)\s*<\s*(?P<flimit>[^;()]+?)\s*;\s*(?P=fk)\s*=\s*\(\s*(?P=fk)\s*\+\s*1\s*\)\s*&\s*{MASK}\s*\))\s*{{"
    ));
    let step_mask = MASK;
    let cont = re(r"\bcontinue\b");
    let mut result = vec![];
    for head in finditer(&head_re, &clean, opening, end) {
        let (hs, he) = span(&head, 0);
        let g = |n: usize| grp(&clean, &head, n);
        let in_for = g(6).is_some();
        let k = st(g(6).or(g(2)).unwrap());
        let i = st(g(7).or(g(3)).unwrap());
        let mask = st(g(8).or(g(4)).unwrap());
        let limit = st(g(9).or(g(5)).unwrap());
        let brace = he - 1;
        let Some(stop) = close(&clean, brace, '{', '}') else { continue };
        if stop == 0 || k == i || uses(sl(&clean, stop, end), &k) || uses(sl(&clean, stop, end), &i) {
            continue;
        }
        let inner = sl(&clean, brace + 1, stop - 1);
        let tail;
        if in_for {
            if cont.search(inner, 0).is_some() {
                continue;
            }
            tail = rstrip(inner).len();
        } else {
            let step = re(&format!(r"(?<![\w.>]){k}\s*=\s*\(\s*{k}\s*\+\s*1\s*\)\s*&\s*{step_mask}\s*;\s*$")).search(inner, 0);
            let Some(step) = step else { continue };
            let before = rstrip(&inner[..step[0].unwrap()]);
            if let Some(&c) = before.last() {
                if !(c == ';' || c == '}' || c == '{') {
                    continue;
                }
            }
            tail = step[0].unwrap();
        }
        if writes(&inner[..tail], &k) || writes(&inner[..tail], &i) {
            continue;
        }
        let indent = g(1).unwrap();
        let step_indent = cat(&[indent, &cs("    ")]);
        let raw = sl(source, brace + 1, stop - 1);
        let first = after_declarations(&inner[..tail]);
        let rest = rstrip(sl(raw, first, tail));
        let body = cat(&[
            rstrip(sl(raw, 0, first)),
            &cs("\n"),
            &step_indent,
            &cs(&format!("{k} = {i} & {mask};")),
            rest,
            &cs("\n"),
            &step_indent,
            &cs(&format!("{i}++;\n")),
            indent,
        ]);
        let lp = cat(&[indent, &cs(&format!("while (({i} & {mask}) < {limit}) {{")), &body, &cs("}")]);
        let value = if mask.starts_with("0x") || mask.starts_with("0X") {
            u32::from_str_radix(&mask[2..], 16).unwrap()
        } else {
            mask.parse().unwrap()
        };
        result.push((cat(&[sl(source, 0, hs), &lp, sl(source, stop, source.len())]), i, value, k));
    }
    result
}

/// `_narrowed`: `Err(())` where the Python would raise.
fn narrowed(source: &[char], name: &[char], counter: &str, value: u32) -> Result<Option<Text>, ()> {
    let sp = find(source, name).ok_or(())?;
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{').ok_or(())?;
    let end = close(&clean, opening, '{', '}').ok_or(())?;
    let region = sl(&clean, opening, end);
    let declaration = re(&format!(r"(?m)^[ \t]*(s32|u32|int|unsigned int)\s+{counter}\s*;")).search(region, 0);
    let width = match value {
        255 => "u8",
        65535 => "u16",
        _ => return Ok(None),
    };
    let Some(d) = declaration else { return Ok(None) };
    let mut body = cat(&[sl(&clean, opening, opening + d[0].unwrap()), sl(&clean, opening + d[1].unwrap(), end)]);
    let mask = format!(r"(?:0[xX]{value:X}|0[xX]{value:x}|{value})\b");
    let allowed = [
        format!(r"(?<![\w.>]){counter}\s*&\s*{mask}"),
        format!(r"\(\s*{width}\s*\)\s*{counter}\b"),
        format!(r"(?<![\w.>]){counter}\s*(?:\+\+|\+=\s*1\s*;|=\s*0\s*;)"),
    ];
    for p in allowed {
        body = super::csource::sub(&re(&p), &body, &[]);
    }
    if uses(&body, counter) {
        return Ok(None);
    }
    let (start, stop) = (opening + d[2].unwrap(), opening + d[3].unwrap());
    Ok(Some(cat(&[sl(source, 0, start), &cs(width), sl(source, stop, source.len())])))
}

/// `int(digits) + 1` as decimal text (`\d` admits any Unicode decimal digit).
fn plus_one(digits: &[char]) -> String {
    let mut d: Vec<u8> = digits.iter().map(|&c| decimal_value(c) as u8).collect();
    let mut i = d.len();
    loop {
        if i == 0 {
            d.insert(0, 1);
            break;
        }
        i -= 1;
        if d[i] == 9 { d[i] = 0 } else { d[i] += 1; break; }
    }
    let s: String = d.iter().map(|&x| (b'0' + x) as char).collect();
    let t = s.trim_start_matches('0');
    if t.is_empty() { "0".into() } else { t.into() }
}

fn scaled(source: &[char], copy: &str) -> Text {
    let r = re(&format!(r"\(\s*{copy}\s*\*\s*(\d+)\s*\)\s*\+\s*{copy}\b(?!\s*[*/.\[(-])"));
    sub_with(&r, source, |t, m| cs(&format!("{copy} * {}", plus_one(grp(t, &m.to_vec(), 1).unwrap()))))
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: BTreeSet<Text> = BTreeSet::new();
    seen.insert(source.to_vec());
    for (res, counter, value, copy) in resumed(source, name) {
        let narrow = narrowed(&res, name, &counter, value).ok()?;
        let n_or = match &narrow {
            Some(n) if !n.is_empty() => n.clone(),
            _ => res.clone(),
        };
        let children = [Some(res.clone()), narrow.clone(), Some(scaled(&n_or, &copy)), Some(scaled(&res, &copy))];
        for child in children.into_iter().flatten() {
            if !child.is_empty() && !seen.contains(&child) {
                seen.insert(child.clone());
                result.push((FAMILY.to_string(), child));
            }
        }
    }
    result.truncate(8);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "counter_resume_loop.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
