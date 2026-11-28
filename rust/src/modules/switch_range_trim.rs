//! switch_range_trim.py: a switch's jump table as narrow as the target's range check (labels beyond it removed).
//! `None` (ni): `int(x, 0)` raises in Python (a decimal with leading zeros) or does not fit.
use super::csource::{blank, find};
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{close, finditer, group, re, slice, span};
use super::switch_range_repairs::ranges;
use super::volatile_cast_unpin;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "switch_range_trim";
const UNPIN: &str = "switch_range_trim_unpin";
const LIMIT: usize = 2;
const NUMBER: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)";

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{');
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let checks = ranges(asm)?;
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    if checks.is_empty() {
        return Some(vec![]);
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let case_one = re(&format!(r"\bcase\s+({NUMBER})\s*:"));
    for switch in re(r"\bswitch\s*\(").find_all(slice(&clean, opening, end)) {
        let head = opening + switch[1].unwrap() - 1;
        let from = close(&clean, head, '(', ')').unwrap_or(head);
        let Some(block_open) = (from..clean.len()).find(|&i| clean[i] == '{') else { continue };
        let Some(block_close) = close(&clean, block_open, '{', '}') else { continue };
        let Some(default) = re(r"\bdefault\s*:").search(slice(&clean, block_open, block_close), 0) else { continue };
        let before = slice(&clean, block_open, block_open + default[0].unwrap());
        let Some(run) = re(&format!(r"(?:\bcase\s+{NUMBER}\s*:\s*)+$")).search(before, 0) else { continue };
        let (rs, re_) = span(&run, 0);
        let run_text = &before[rs..re_];
        let labels = finditer(&re(&format!(r"\bcase\s+({NUMBER})\s*:\s*")), run_text, 0, run_text.len());
        let mut bodies = vec![];
        let first = slice(&clean, block_open, block_open + rs);
        for m in case_one.find_all(first) {
            bodies.push(int0(group(first, &m, 1))?);
        }
        let second = slice(&clean, block_open + default[1].unwrap(), block_close);
        for m in case_one.find_all(second) {
            bodies.push(int0(group(second, &m, 1))?);
        }
        for &(start, count) in &checks {
            let top = start + count - 1;
            if bodies.iter().any(|&v| !(start <= v && v <= top)) {
                continue;
            }
            let mut outside = vec![];
            for hit in &labels {
                let v = int0(group(run_text, hit, 1))?;
                if !(start <= v && v <= top) {
                    outside.push(span(hit, 0));
                }
            }
            if outside.is_empty() || outside.len() == labels.len() {
                continue;
            }
            let offset = block_open + rs;
            let mut text = source.to_vec();
            outside.sort_by(|a, b| b.0.cmp(&a.0));
            for (a, b) in outside {
                let mut t: Text = text[..offset + a].to_vec();
                t.extend_from_slice(&text[(offset + b).min(text.len())..]);
                text = t;
            }
            if !result.iter().any(|(_, t)| *t == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(LIMIT);
    for (_, text) in result.clone() {
        if let Some((_, plain)) = volatile_cast_unpin::variants(&text, name).into_iter().next() {
            result.push((cs(UNPIN), plain));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_range_trim.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1]), &text(a[2])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
