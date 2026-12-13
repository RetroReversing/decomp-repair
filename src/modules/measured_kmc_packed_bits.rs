//! measured_kmc_packed_bits.py: regroup an observed packed-bit expression to recover KMC's register schedule.
use super::integer_repair_support::{edit, view, IDENT};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, span};
use super::{cs, escape};

type Text = Vec<char>;
const TARGET: &str = "andi $v0, $s0, 31\nbeqz $v0, 96\nsll $a0, $v0, 12\nlw $s1, 24($s2)\nsll $v0, $v0, 1\nlui $v1, 256\nor $v0, $v0, $v1\nor $a0, $a0, $v0\nsw $a0, ($s1)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `variants(source, name, header, rows)`: `rows` are `(marker, target, candidate)`. `None`: a hexadecimal digit
/// outside ASCII in an assembly row (Python's `int` reads it): keep the Python.
pub fn variants(source: &[char], name: &[char], rows: &[Vec<Text>]) -> Option<Vec<(Text, Text)>> {
    if rows.len() != 31 {
        return Some(vec![]);
    }
    let lefts: Vec<Text> = rows.iter().map(|r| r[1].clone()).filter(|l| !l.is_empty()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changed = vec![];
    for r in rows.iter().filter(|r| r[0] != [' ']) {
        changed.push(normalized_integer_lines(&[r[1].clone(), r[2].clone()])?);
    }
    let want = |a: &str, b: &str| changed.iter().any(|c| c.len() == 2 && c[0] == cs(a) && c[1] == cs(b));
    let hay = cs(TARGET);
    let found = target.windows(hay.len()).any(|w| w == &hay[..]);
    if !found || !want("sll $v0, $v0, 1", "") || !want("", "sll $v1, $a0, 1") {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    part.end = end;
    let body = part.body().to_vec();
    let expression = re(&format!(
        r"\(\(\s*(?P<value>{IDENT})\s*<<\s*(?:0[xX]0*[cC]|12)\s*\)\s*\|\s*\(\(\s*(?P=value)\s*\*\s*2\s*\)\s*\|\s*0[xX]0*1000000\s*\)\s*\)"
    ));
    let Some(hit) = expression.search(&body, 0) else { return Some(vec![]) };
    let value = group(&body, &hit, 1).to_vec();
    let v = esc(&value);
    let prefix = &body[..hit[0].unwrap()];
    let Some(mask) = re(&format!(r"\b{v}\s*=\s*{IDENT}\s*&\s*(?:0[xX]0*1[fF]|31)\s*;")).search(prefix, 0) else { return Some(vec![]) };
    if re(&format!(r"\bs32\s+{v}\s*;")).search(prefix, 0).is_none()
        || re(&format!(r"\b{v}\s*(?:[+*/&|^-]?=|\+\+|--)")).search(&prefix[mask[1].unwrap()..], 0).is_some()
        || re(&format!(r"(?&)\s*{v}\b")).search(&body, 0).is_some()
        || re(r"\bvolatile\b").search(&body, 0).is_some()
    {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let (a, b) = span(&hit, 0);
    let mut text = cs("(((");
    text.extend_from_slice(&value);
    text.extend(cs(" << 12) | 0x01000000) | ("));
    text.extend_from_slice(&value);
    text.extend(cs(" << 1))"));
    Some(vec![(cs("measured_packed_bit_schedule"), edit(source, &[(start + a, start + b, text)]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{items, list, s, text, tuple};
    match name {
        "measured_kmc_packed_bits.variants" => {
            let rows: Vec<Vec<Text>> = items(a[3]).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &rows) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
