//! float_value_stage.py: a float expression bound for an integer store or a call argument, staged in a float local. Complete.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{finditer, group, re, slice, slice_from};
use super::wave3_m_util::{lstrip, rstrip};
use super::{cs, rx};
use crate::pyre::{Regex, DOTALL};

fn rxs(p: &str) -> Regex {
    rx(&[&cs(p)], DOTALL)
}

type Text = Vec<char>;

const FAMILY: &str = "float_value_stage";
const LIMIT: usize = 8;
const LOCAL: &str = "staged_value";

type Site = (usize, usize, usize, Option<Text>);

fn value(text: &[char]) -> bool {
    re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?[fF]\b").search(text, 0).is_some()
        && re(r"(?<=[\w\)\]])\s*(?:[*/+]|-(?!>))").search(text, 0).is_some()
        && re(r"(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][+-]?\d+)?(?![\dfFeE.\w])|\b(?:double|f64)\b").search(text, 0).is_none()
        && !called(text)
        && re(r"\+\+|--|(?<![=!<>])=(?!=)|\?|,|&&|\|\|").search(text, 0).is_none()
}

fn called(text: &[char]) -> bool {
    re(r"(?<![\w.>])(?!(?:s8|u8|s16|u16|s32|u32|f32)\b)[A-Za-z_]\w*\s*\(").search(text, 0).is_some()
}

/// `_python_arguments(clean, start, end)`.
fn arguments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, start);
    for index in start..end {
        let c = clean[index];
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if !strip(slice(clean, begin, end)).is_empty() {
        spans.push((begin, end));
    }
    spans
}

fn sites(clean: &[char], lo: usize, hi: usize, floats: &[Text]) -> Vec<Site> {
    let statement = re(r"(?<=[;{}])([ \t\n]*)([^;{}]+);");
    let assign_re = rxs(r"^((?:\*\s*)?[A-Za-z_]\w*(?:\s*(?:\[[^\[\]=]*\]|\.\s*\w+|->\s*\w+))*)\s*=(?!=)\s*(.+)$");
    let call_re = rxs(r"^([A-Za-z_]\w*)\s*\((.*)\)$");
    let mut out: Vec<Site> = vec![];
    for hit in finditer(&statement, clean, lo, hi) {
        let t = group(clean, &hit, 2);
        let base = hit[4].unwrap();
        let lead = group(clean, &hit, 1);
        let indent: Option<Text> = if lead.contains(&'\n') { Some(lead[lead.iter().rposition(|&c| c == '\n').unwrap() + 1..].to_vec()) } else { None };
        if let Some(a) = assign_re.match_at(t, 0) {
            if !floats.iter().any(|f| f[..] == *strip(group(t, &a, 1))) && value(group(t, &a, 2)) {
                out.push((base, base + a[4].unwrap(), base + a[5].unwrap(), indent));
            }
            continue;
        }
        let tr = rstrip(t);
        let Some(call) = call_re.match_at(tr, 0) else { continue };
        let callee = group(tr, &call, 1);
        if ["if", "for", "while", "switch", "return", "sizeof"].iter().any(|k| callee == &cs(k)[..]) {
            continue;
        }
        let inner = group(tr, &call, 2).to_vec();
        let spans = arguments(&inner, 0, inner.len());
        let args: Vec<&[char]> = spans.iter().map(|&(a, b)| &inner[a..b]).collect();
        let staged: Vec<usize> = (0..args.len()).filter(|&i| value(args[i])).collect();
        if staged.len() != 1 {
            continue;
        }
        let assign = re(r"\+\+|--|(?<![=!<>])=(?!=)");
        if args.iter().enumerate().any(|(i, a)| i != staged[0] && (called(a) || assign.search(a, 0).is_some())) {
            continue;
        }
        let (mut start, mut end) = spans[staged[0]];
        let arg = args[staged[0]];
        start += arg.len() - lstrip(arg).len();
        end -= arg.len() - rstrip(arg).len();
        out.push((base, base + call[4].unwrap() + start, base + call[4].unwrap() + end, indent));
    }
    out.truncate(LIMIT);
    out
}

fn apply(source: &[char], opening: usize, sites: &[Site], local: &[char]) -> Text {
    let mut source = source.to_vec();
    for (start, lo, hi, indent) in sites.iter().rev() {
        let gap: Text = match indent {
            Some(i) => {
                let mut g = cs("\n");
                g.extend_from_slice(i);
                g
            }
            None => cs(" "),
        };
        let mut next = slice(&source, 0, *start).to_vec();
        next.extend_from_slice(local);
        next.extend(cs(" = "));
        next.extend_from_slice(slice(&source, *lo, *hi));
        next.push(';');
        next.extend_from_slice(&gap);
        next.extend_from_slice(slice(&source, *start, *lo));
        next.extend_from_slice(local);
        next.extend_from_slice(slice_from(&source, *hi));
        source = next;
    }
    let mut out = slice(&source, 0, opening + 1).to_vec();
    out.extend(cs("\n    f32 "));
    out.extend_from_slice(local);
    out.push(';');
    out.extend_from_slice(slice_from(&source, opening + 1));
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let body = slice(&clean, span.0, span.1);
    if re(r"\b(?:volatile|asm|__asm__)\b").search(body, 0).is_some() || re(r"\bf32\b").search(source, 0).is_none() {
        return vec![];
    }
    let floats: Vec<Text> = re(r"\b(?:f32|float)\s+([A-Za-z_]\w*)").find_all(body).iter().map(|m| group(body, m, 1).to_vec()).collect();
    let sites = sites(&clean, opening, span.1, &floats);
    if sites.is_empty() {
        return vec![];
    }
    let (mut local, mut number) = (cs(LOCAL), 2);
    while re(&format!(r"\b{}\b", local.iter().collect::<String>())).search(source, 0).is_some() {
        local = cs(&format!("{LOCAL}{number}"));
        number += 1;
    }
    let mut groups: Vec<Vec<Site>> = sites.iter().map(|s| vec![s.clone()]).collect();
    if sites.len() > 1 {
        groups.push(sites.clone());
    }
    groups.iter().map(|g| (cs(FAMILY), apply(source, opening, g, &local))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_value_stage.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
