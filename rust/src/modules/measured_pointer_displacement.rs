//! measured_pointer_displacement.py: stage a byte pointer displacement for a measured MIPS register mismatch.
//! Public: [`variants`]`(source, name, header, rows)`. `None` (`ni`) only where Python raises (`normalized_integer_lines` on a
//! non-ASCII hexadecimal digit, an `int` it rejects).
use super::csource::blank;
use super::integer_repair_support::{edit, integer, view, IDENT, NUMBER};
use super::measured_kmc_byte_or::{statement, Row};
use super::mips::normalized_integer_lines;
use super::narrow_store_repairs::declared;
use super::operand_lifetime_repairs::escaped;
use super::pattern_repairs::{finditer, group, py_int, re_m, slice};
use super::wave3_m_util::fullmatch;
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const REG: &str = r"\$[a-z0-9]+";

fn full(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(p)], 0, t)
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<Text> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?;
    let candidate = normalized_integer_lines(&rights)?;
    let add_p = format!(r"addu ({REG}), ({REG}), ({REG})");
    let off_p = format!(r"addiu ({REG}), ({REG}), -(\d+)");
    let mut evidence: BTreeSet<i128> = BTreeSet::new();
    for w in target.windows(2) {
        let (first, second) = (&w[0], &w[1]);
        let (Some(add), Some(off)) = (full(&add_p, first), full(&off_p, second)) else { continue };
        let (aout, ooutg, obase) = (group(first, &add, 1), group(second, &off, 1), group(second, &off, 2));
        if ooutg != aout || obase != aout {
            continue;
        }
        let amount = group(second, &off, 3);
        for v in candidate.windows(2) {
            let (a, b) = (&v[0], &v[1]);
            let (Some(_), Some(step)) = (full(&add_p, a), full(&off_p, b)) else { continue };
            if a == first && group(b, &step, 2) == aout && group(b, &step, 1) != group(b, &step, 2) && group(b, &step, 3) == amount {
                evidence.insert(py_int(amount, 10)?);
            }
        }
    }
    if evidence.is_empty() {
        return none;
    }
    let Some(part) = view(source, name) else { return none };
    let mut text = header.to_vec();
    text.push('\n');
    text.extend_from_slice(source);
    let define = re_m(&format!(r"^\s*#\s*define\s+({IDENT})"));
    let blanked = blank(&text);
    let macros: BTreeSet<Text> = finditer(&define, &blanked, 0, blanked.len()).iter().map(|m| group(&blanked, m, 1).to_vec()).collect();
    let assign = re_m(&format!(
        r"\b({IDENT})\s*=\s*\(\s*({IDENT})\s*\+\s*({IDENT})\s*\)\s*-\s*({NUMBER})\s*;"
    ));
    for hit in finditer(&assign, &part.clean, part.opening + 1, part.end - 1) {
        let (dst, base, offset, amount) = (
            group(&part.clean, &hit, 1),
            group(&part.clean, &hit, 2),
            group(&part.clean, &hit, 3),
            group(&part.clean, &hit, 4),
        );
        let start = hit[0].unwrap();
        if !evidence.contains(&integer(amount)?) || !statement(&part, start) {
            continue;
        }
        let roles: BTreeSet<&[char]> = [dst, base, offset].into_iter().collect();
        if roles.len() != 3 || roles.iter().any(|r| macros.contains(*r)) || escaped(part.body(), dst) {
            continue;
        }
        let ptr = Some((cs("void"), cs("*")));
        if declared(&part, dst, start, header) != ptr
            || declared(&part, base, start, header) != ptr
            || declared(&part, offset, start, header) != Some((cs("s32"), vec![]))
        {
            continue;
        }
        let s = |t: &[char]| -> String { t.iter().collect() };
        let replacement = format!("{0} = {1} + {2}; {0} = (void *)((char *){0} - {3});", s(dst), s(base), s(offset), s(amount));
        let end = hit[1].unwrap();
        return Some(vec![("split_pointer_displacement".to_string(), edit(source, &[(start, end, cs(&replacement))]))]);
    }
    let _ = slice;
    none
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_pointer_displacement.variants" => {
            let rows: Vec<Row> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".to_string(),
            })
        }
        _ => None,
    }
}
