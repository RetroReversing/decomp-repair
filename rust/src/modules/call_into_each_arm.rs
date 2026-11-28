//! call_into_each_arm.py: a call written once after an `if`/`else` chain, written at the end of each arm.
//! `variants(source, name)`: `None` (keep the Python) only when `brace_pairs` hands the span back to Python (never for a
//! function `view` found).
use super::arm_block_support::{arm_chain, brace_pairs, indentation, line_start, IDENT, KEYWORDS};
use super::csource::{grp, strip};
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip};
use super::wave5_l_util::{answer, Text};
use super::cs;
use std::collections::{BTreeSet, HashMap};

const FAMILY: &str = "call_into_each_arm";

/// `_assigned(text)`.
fn assigned(text: &[char]) -> BTreeSet<Text> {
    re(&format!(r"(?<![\w.>\]])({IDENT})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)"))
        .find_all(text)
        .iter()
        .map(|m| grp(text, m, 1).unwrap().to_vec())
        .collect()
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let pairs = match brace_pairs(clean, part.opening as isize, part.end as isize)? {
        Some(p) if !p.is_empty() => p,
        _ => return Some(vec![]),
    };
    let by_close: HashMap<usize, usize> = pairs.iter().map(|&(o, c)| (c, o)).collect();
    let call = re_m(&format!(r"^([ \t]*)({IDENT})\s*\("));
    let exits = re(r"(?:return|goto|break|continue)\b[^;{}]*;\s*$");
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&call, clean, part.opening + 1, part.end.saturating_sub(1)) {
        let callee = grp(clean, &hit, 2).unwrap();
        if KEYWORDS.iter().any(|k| cs(k) == callee) {
            continue;
        }
        let opening = hit[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '(', ')') else { continue };
        if end == 0 {
            continue;
        }
        let Some(stop) = re(r";[ \t]*(?=\n)").match_at(clean, end) else { continue };
        let before = rstrip(&clean[..hit[0].unwrap()]);
        if before.last() != Some(&'}') {
            continue;
        }
        let Some(blocks) = arm_chain(clean, &by_close, before.len() - 1) else { continue };
        let mut arms: Text = vec![];
        for (i, &(a, b)) in blocks.iter().enumerate() {
            if i > 0 {
                arms.push(' ');
            }
            arms.extend_from_slice(&clean[a + 1..b]);
        }
        let arguments = &clean[opening + 1..end - 1];
        let names: BTreeSet<Text> = re(IDENT).find_all(arguments).iter().map(|m| arguments[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
        if names.intersection(&assigned(&arms)).next().is_none() {
            continue;
        }
        let mut edits = vec![];
        let mut broke = false;
        for &(a, b) in &blocks {
            if exits.search(rstrip(&clean[a + 1..b]), 0).is_some() {
                continue;
            }
            let ls = line_start(clean, b as isize)?;
            if !strip(&clean[ls..b]).is_empty() {
                broke = true;
                break;
            }
            let mut inner = indentation(clean, b as isize)?;
            inner.extend(cs("  "));
            let (cstart, _) = (hit[4].unwrap(), 0);
            let mut text = inner;
            text.extend_from_slice(strip(&source[cstart..end]));
            text.extend(cs(";\n"));
            edits.push((ls, ls, text));
        }
        if broke || edits.is_empty() {
            continue;
        }
        let first = line_start(clean, hit[0].unwrap() as isize)?;
        let last = stop[1].unwrap();
        edits.push((first, last + 1, vec![]));
        let text = edit(source, &edits);
        if text != source && !out.iter().any(|(_, t)| *t == text) {
            out.push((FAMILY.to_string(), text));
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_into_each_arm.variants" => Some(answer(variants(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
