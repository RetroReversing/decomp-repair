//! pointer_scale_all_repairs.py: every byte step on a typed pointer, rewritten together (offered when there are at least two).
use super::pointer_scale_repairs::edits;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "pointer_byte_step_all";

/// `variants(source, name, asm='')`: `None` where `pointer_scale_repairs.edits` hands back to Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let mut found = edits(source, name, asm)?;
    found.sort();
    found.dedup();
    let mut chosen: Vec<(usize, usize, Text)> = vec![];
    for (start, end, text) in found {
        let keep = match chosen.last() {
            None => true,
            Some(last) => start >= last.1 && start != last.0,
        };
        if keep {
            chosen.push((start, end, text));
        }
    }
    if chosen.len() < 2 {
        return Some(vec![]);
    }
    let mut out = source.to_vec();
    for (start, end, text) in chosen.iter().rev() {
        let mut next = out[..(*start).min(out.len())].to_vec();
        next.extend_from_slice(text);
        next.extend_from_slice(&out[(*end).min(out.len())..]);
        out = next;
    }
    Some(vec![(FAMILY.chars().collect(), out)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_scale_all_repairs.variants" => Some(variants(&text(a[0]), &text(a[1]), &text(a[2])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
