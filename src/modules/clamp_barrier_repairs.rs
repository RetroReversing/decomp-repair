//! clamp_barrier_repairs.py: a clamp whose difference the target computes twice (KMC GCC 2.7.2).
//! `variants(source, name, limit)`; a negative `limit` (Python slices from the end) is left to the Python.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::{cs, escape, rx};

const FAMILY: &str = "clamp_difference_barrier";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)";
const OPERAND: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_BARRIERS[i].format(x=operand)`.
fn barrier(style: usize, x: &[char]) -> Text {
    match style {
        0 => join(&[&cs("(s16) "), x]),
        1 => join(&[&cs("("), x, &cs(" & 0xFF)")]),
        _ => join(&[&cs("(s8) "), x]),
    }
}

/// `_mixed(clean, start, operand)`: the barrier style that suits how the operand was made.
fn mixed(clean: &[char], start: usize, operand: &[char]) -> usize {
    let before = slice(clean, 0, start);
    let assign = rx(&[&cs(r"(?<![\w.>])"), &escape(operand), &cs(r"\s*=(?!=)\s*([^;]*);")], 0);
    let last = finditer(&assign, before, 0, before.len()).pop();
    let text: &[char] = match &last {
        Some(m) => group(before, m, 1),
        None => &[],
    };
    if re(r">>\s*(?:8|16)\b|&\s*0[xX]F{4}\b|\(\s*u16\s*\)|\bu16\b|\bH\s*\(").search(text, 0).is_some() { 1 } else { 0 }
}

struct Site {
    start: usize,
    end: usize,
    indent: Text,
    test: Text,
    operand: Text,
    constant: Text,
}

fn sites(source: &[char], name: &[char]) -> Option<(Vec<Site>, Text)> {
    let part = view(source, name)?;
    let clean = part.clean.clone();
    let test_re = re(&format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<test>[A-Za-z_]\w*)\s*=\s*(?P<operand>{OPERAND})\s*-\s*(?P<const>{NUMBER})\s*;[ \t]*\n"
    ));
    let mut found = vec![];
    for m in finditer(&test_re, &clean, part.opening + 1, part.end - 1) {
        let (ms, me) = span(&m, 0);
        let (indent, test, operand, constant) = (group(&clean, &m, 1), group(&clean, &m, 2), group(&clean, &m, 3), group(&clean, &m, 4));
        if test == operand {
            continue;
        }
        let window = slice(&clean, me, me + 80);
        let guard_re = rx(&[&cs(r"[ \t]*if\s*\(\s*"), test, &cs(r"\s*>=\s*0\s*\)\s*\{?")], 0);
        let Some(guard) = guard_re.match_at(window, 0) else { continue };
        let ge = guard[1].unwrap();
        let arm = slice(&clean, me + ge, me + ge + 240);
        let again_re = rx(&[&cs(r"\b\w+\s*=\s*"), &escape(operand), &cs(r"\s*-\s*"), &escape(constant), &cs(r"\s*;")], 0);
        let Some(again) = again_re.search(arm, 0) else { continue };
        let o = escape(operand);
        let changed = rx(
            &[&cs(r"(?<![\w.>])"), &o, &cs(r"\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|[+-]{2}\s*"), &o, &cs(r"\b|\b"), &o, &cs(r"\s*[+-]{2}")],
            0,
        );
        if changed.search(slice(arm, 0, span(&again, 0).0), 0).is_some() {
            continue;
        }
        found.push(Site { start: ms, end: me, indent: indent.to_vec(), test: test.to_vec(), operand: operand.to_vec(), constant: constant.to_vec() });
    }
    Some((found, clean))
}

fn line(site: &Site, b: &[char]) -> Text {
    join(&[&site.indent, &site.test, &cs(" = "), b, &cs(" - "), &site.constant, &cs(";\n")])
}

/// `variants(source, name, limit=12)`.
pub fn variants(source: &[char], name: &[char], limit: usize) -> Vec<(String, Text)> {
    let (found, clean) = sites(source, name).unwrap_or((vec![], vec![]));
    let mut result = vec![];
    for site in &found {
        for style in 0..3 {
            let e: Edit = (site.start, site.end, line(site, &barrier(style, &site.operand)));
            result.push((FAMILY.to_string(), edit(source, &[e])));
        }
    }
    let mut combined = vec![];
    if found.len() > 1 {
        for style in 0..4 {
            let edits: Vec<Edit> = found
                .iter()
                .map(|s| {
                    let st = if style == 3 { mixed(&clean, s.start, &s.operand) } else { style };
                    (s.start, s.end, line(s, &barrier(st, &s.operand)))
                })
                .collect();
            combined.push((FAMILY.to_string(), edit(source, &edits)));
        }
    }
    combined.extend(result);
    combined.truncate(limit);
    combined
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "clamp_barrier_repairs.variants" => {
            let limit = if a.len() > 2 { int(a[2]) } else { 12 };
            if limit < 0 {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1]), limit as usize), |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
