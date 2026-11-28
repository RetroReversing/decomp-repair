//! stack_array_extent.py: a stack array handed to a call, grown to the room the target's frame gives it.
//! `variants` answers `None` (keep the Python) when the assembly holds a stack offset or the source an array count that
//! Python's `int(text, 0)` rejects (leading-zero decimal), or a number beyond 30 digits / non-ASCII.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re, re_m};
use super::stack_extent_repairs::{int0, size_of, stack_marks};

const FAMILY: &str = "stack_array_extent";
type S = Vec<char>;

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(S, S)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let marks = stack_marks(asm)?;
    let array = re_m(
        r"^([ \t]*)([A-Za-z_]\w*)\s+(sp([0-9A-Fa-f]+))\s*\[\s*(0x[0-9A-Fa-f]+|\d+)\s*\]\s*;",
    );
    let mut result: Vec<(S, S)> = vec![];
    for hit in finditer(&array, &clean, opening, end) {
        let g = |k: usize| &clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()];
        let (var, off_text, count_text) = (g(3), g(4), g(5));
        if off_text.len() > 30 {
            return None;
        }
        let offset = i128::from_str_radix(&off_text.iter().collect::<String>(), 16).ok()?;
        let count = int0(count_text).ok()?;
        let Some(size) = size_of(&g(2).iter().collect::<String>()) else { continue };
        if count < 1 {
            continue;
        }
        let rest = &clean[hit[1].unwrap()..end];
        let v: String = var.iter().collect();
        if re(&format!(r"[(,]\s*{v}\s*[,)]")).search(rest, 0).is_none() {
            continue;
        }
        let Some(&later) = marks.iter().find(|&&m| m >= offset + count * size) else { continue };
        let room = later - offset;
        if room > 0x400 || room / size <= count {
            continue;
        }
        let (c0, c1) = (hit[10].unwrap(), hit[11].unwrap());
        for wanted in (count + 1)..=(room / size) {
            let mut text = source[..c0].to_vec();
            text.extend(wanted.to_string().chars());
            text.extend_from_slice(&source[c1..]);
            result.push((FAMILY.chars().collect(), text));
            if result.len() >= 4 {
                return Some(result);
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stack_array_extent.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".into(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
