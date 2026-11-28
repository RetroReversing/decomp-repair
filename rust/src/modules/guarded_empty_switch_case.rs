//! guarded_empty_switch_case.py: an empty final case when a jump-table guard proves a larger range than the C switch.
//! `None` (keep the Python): `int(v, 0)` raises (a decimal label with a leading zero) or a value exceeds 128 bits.
use super::cs;
use super::csource::{splitlines, strip};
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, py_int, re, rstrip};
use super::switch_empty_case::switches;
use super::wave3_m_util::{fullmatch, grp, int0, sub};

type Text = Vec<char>;
const FAMILY: &str = "guarded_empty_switch_case";
const MAX_CHILDREN: usize = 24;
const MAX_BOUND: i128 = 256;

fn t(x: &[char]) -> String { x.iter().collect() }
fn full(p: &str, x: &[char]) -> Option<Vec<Option<usize>>> { fullmatch(&[&cs(p)], 0, x) }

/// `bounds(asm)`: counts proved by straight-line `sltiu; beqz; sll; lui; addu; lw; jr` dispatches (sorted). `None`:
/// a count `int` cannot read in an `i128`.
pub fn bounds(asm: &[char]) -> Option<Vec<i128>> {
    let lead = re(r"^\s*(?:/\*.*?\*/\s*)?");
    let space = re(r"\s+");
    let comma = re(r"\s*,\s*");
    let mut lines: Vec<Text> = vec![];
    for line in splitlines(asm) {
        let line = strip(&sub(&lead, &[], line, 0)).to_vec();
        let text = t(&line);
        if line.is_empty() || text.ends_with(':') || ["glabel ", "endlabel ", "nonmatching "].iter().any(|p| text.starts_with(p)) {
            lines.push(vec![]);
        } else {
            lines.push(sub(&comma, &cs(", "), &sub(&space, &cs(" "), &line, 0), 0));
        }
    }
    let mut found: Vec<i128> = vec![];
    if lines.len() < 7 { return Some(found) }
    for i in 0..lines.len() - 6 {
        let Some(guard) = full(r"sltiu \$(\w+), \$(\w+), (0x[0-9a-fA-F]+|\d+)", &lines[i]) else { continue };
        let (result, index, count) = (t(grp(&lines[i], &guard, 1).unwrap()), t(grp(&lines[i], &guard, 2).unwrap()), grp(&lines[i], &guard, 3).unwrap().to_vec());
        if result == index || result == "at" { continue }
        if full(&format!(r"beqz \${result}, \S+"), &lines[i + 1]).is_none() { continue }
        if full(&format!(r"sll \${result}, \${index}, (?:2|0x2)"), &lines[i + 2]).is_none() { continue }
        let Some(table) = full(r"lui \$at, %hi\((\w+)\)", &lines[i + 3]) else { continue };
        if full(&format!(r"addu \$at, \$at, \${result}"), &lines[i + 4]).is_none() { continue }
        let tname = t(grp(&lines[i + 3], &table, 1).unwrap());
        let Some(dest) = full(&format!(r"lw \$(\w+), %lo\({tname}\)\(\$at\)"), &lines[i + 5]) else { continue };
        let dname = t(grp(&lines[i + 5], &dest, 1).unwrap());
        if full(&format!(r"jr \${dname}"), &lines[i + 6]).is_none() { continue }
        let hex = count.len() >= 2 && count[0] == '0' && (count[1] == 'x' || count[1] == 'X');
        let size = py_int(&count, if hex { 16 } else { 10 })?;
        if (3..=MAX_BOUND).contains(&size) && !found.contains(&size) { found.push(size) }
    }
    found.sort();
    Some(found)
}

/// `int(v, 0)` for a `case` label (`-?(0x...|\d+)`); `None` when Python raises or the value is huge.
fn label_value(g: &[char]) -> Option<i128> {
    let (neg, digits) = if g[0] == '-' { (true, &g[1..]) } else { (false, g) };
    let v = int0(digits).ok()??;
    Some(if neg { -(v as i128) } else { v as i128 })
}

/// `variants(source, name, asm)`; `None` keeps the Python (see the module comment).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let counts = bounds(asm)?;
    let part = if counts.is_empty() { None } else { view(source, name) };
    let Some(part) = part else { return Some(vec![]) };
    let case = re(r"(?<![\w])case\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*:");
    let other = re(r"(?<![\w])case\b");
    let mut out: Vec<(Text, Text)> = vec![];
    for (brace, end, body) in switches(&part.clean, part.opening, part.end) {
        let matches = finditer(&case, &body, 0, body.len());
        let mut values: Vec<i128> = vec![];
        for m in &matches {
            let v = label_value(grp(&body, m, 1).unwrap())?;
            if !values.contains(&v) { values.push(v) }
        }
        if values.is_empty() || *values.iter().min().unwrap() < 0 || matches.len() != finditer(&other, &body, 0, body.len()).len() { continue }
        let default = re(r"(?<![\w])default\s*:").search(&body, 0);
        for &count in &counts {
            let outside: Vec<i128> = values.iter().copied().filter(|&v| v >= count).collect();
            if outside.len() == 1 && default.is_none() {
                let emp = re(r"(?<![\w])case\s+(-?(?:0[xX][0-9A-Fa-f]+|\d+))\s*:\s*break\s*;");
                for e in finditer(&emp, &body, 0, body.len()) {
                    if label_value(grp(&body, &e, 1).unwrap())? != outside[0] { continue }
                    let (start, stop) = (brace + e[2].unwrap(), brace + e[3].unwrap());
                    for missing in 0..count {
                        if !values.contains(&missing) {
                            let mut child = source[..start].to_vec();
                            child.extend(cs(&missing.to_string()));
                            child.extend_from_slice(&source[stop..]);
                            out.push((cs(FAMILY), child));
                            if out.len() >= MAX_CHILDREN { return Some(out) }
                        }
                    }
                }
            }
            let value = count - 1;
            if values.contains(&value) || *values.iter().max().unwrap() >= value { continue }
            let label = format!("case {value}:");
            let (at, text) = if let Some(d) = &default {
                (brace + d[0].unwrap(), format!("{label} "))
            } else {
                let before = rstrip(&body);
                let ends = re(r"(?:\bbreak|\bcontinue|\breturn\b[^;{}]*|\bgoto\s+\w+)\s*;$").search(before, 0).is_some();
                (end, format!("{}{label} break; ", if ends { "" } else { "break; " }))
            };
            let mut child = source[..at].to_vec();
            child.extend(cs(&text));
            child.extend_from_slice(&source[at..]);
            out.push((cs(FAMILY), child));
            if out.len() >= MAX_CHILDREN { return Some(out) }
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_empty_switch_case.bounds" => Some(match bounds(&text(a[0])) {
            Some(v) => list(&v, |x| x.to_string()),
            None => "ni".to_string(),
        }),
        "guarded_empty_switch_case.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, x)| tuple(&[s(f), s(x)])),
            None => "ni".to_string(),
        }),
        _ => None,
    }
}
