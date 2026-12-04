//! measured_halfword_index.py: correct a target-proven double-scaled halfword index.
//! Public: [`variants`]`(source, name, header, rows, asm)`. `None` (`ni`) only where Python raises (`normalized_integer_lines` on
//! a non-ASCII hexadecimal digit, an `int` it rejects, a `name` `find` does not know) or where `leaf_frame_repairs.variants` does.
use super::csource::{blank, find};
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::leaf_frame_repairs;
use super::measured_kmc_byte_or::Row;
use super::mips::normalized_integer_lines;
use super::narrow_store_repairs::declared;
use super::pattern_repairs::{finditer, group, py_int, re, re_m, slice};
use super::wave3_m_util::fullmatch;
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FRAME: &str = "unused_frame_local";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `_masks(rows)`.
fn masks(rows: &[Row]) -> Option<BTreeSet<i128>> {
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let candidate = normalized_integer_lines(&rights)?;
    let mut result: BTreeSet<(Text, Text, i128)> = BTreeSet::new();
    for (lines, shift) in [(&target, 1), (&candidate, 2)] {
        let mut matches: BTreeSet<(Text, Text, i128)> = BTreeSet::new();
        for w in lines.windows(4) {
            let Some(mask) = full(r"andi (\$\w+), (\$\w+), (\d+)", &w[0]) else { continue };
            let reg: String = escape(group(&w[0], &mask, 1)).iter().collect();
            if full(&format!(r"sll {reg}, {reg}, {shift}"), &w[1]).is_some()
                && full(&format!(r"addu {reg}, {reg}, \$a0"), &w[2]).is_some()
                && full(&format!(r"lhu \$\w+, (?:0)?\({reg}\)"), &w[3]).is_some()
            {
                matches.insert((group(&w[0], &mask, 1).to_vec(), group(&w[0], &mask, 2).to_vec(), py_int(group(&w[0], &mask, 3), 10)?));
            }
        }
        result = if shift == 1 { matches } else { result.intersection(&matches).cloned().collect() };
    }
    Some(result.into_iter().map(|(_, _, m)| m).collect())
}

/// `variants(source, name, header, rows, asm)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let masks = masks(rows)?;
    let part = view(source, name);
    let Some(part) = part.filter(|_| !masks.is_empty()) else { return none };
    let at = find(source, name)?.0;
    let signature = slice(&part.clean, at, part.opening);
    let esc: String = escape(name).iter().collect();
    let Some(param) = full(&format!(r"\s*(?:s32|int)\s+{esc}\s*\(\s*u16\s*\*\s*({IDENT})\s*\)\s*"), signature) else { return none };
    let param = group(signature, &param, 1).to_vec();
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    let blanked = blank(&text);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|m| group(&blanked, m, 1).to_vec()).collect();
    let index = re(&format!(
        r"\*\s*\(\s*\(\s*\(\s*({IDENT})\s*&\s*({NUMBER})\s*\)\s*\*\s*2\s*\)\s*\+\s*({IDENT})\s*\)"
    ));
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&index, &part.clean, part.opening + 1, part.end - 1) {
        let (idx, mask, ptr) = (group(&part.clean, &hit, 1), group(&part.clean, &hit, 2), group(&part.clean, &hit, 3));
        if ptr != param.as_slice() || !masks.contains(&integer(mask)?) || macros.contains(ptr) || macros.contains(idx) {
            continue;
        }
        let start = hit[0].unwrap();
        if declared(&part, ptr, start, header) != Some((cs("u16"), cs("*"))) || declared(&part, idx, start, header) != Some((cs("s32"), vec![])) {
            continue;
        }
        let s = |t: &[char]| -> String { t.iter().collect() };
        let replacement = format!("*(({} & {}) + {})", s(idx), s(mask), s(ptr));
        let fixed = edit(source, &[(start, hit[1].unwrap(), cs(&replacement))]);
        out.push(("halfword_index_scale".to_string(), fixed.clone()));
        for (label, candidate) in leaf_frame_repairs::variants(&fixed, name, asm)? {
            if label == FRAME {
                out.push(("halfword_index_scale_with_frame".to_string(), candidate));
            }
        }
        break;
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_halfword_index.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &text(a[4])) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
