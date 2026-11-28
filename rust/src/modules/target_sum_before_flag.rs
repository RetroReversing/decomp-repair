//! target_sum_before_flag.py: stage a pair of target-observed loads before a zero flag store.
use super::csource::{splitlines, sub};
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, rstrip, lstrip, slice};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "target_sum_before_flag";
const NUM: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn fullmatch(p: &str, t: &[char], flags: u32) -> Option<Vec<Option<usize>>> {
    rx(&[&cs(&format!("(?:{p})\\Z"))], flags).match_at(t, 0)
}

/// `int(text, 0)` for the shapes `NUM` allows: `0x` hex, or decimal digits (a nonzero value with a leading zero is a
/// `ValueError`). `None`: Python raises (or the value does not fit).
fn int0(t: &[char]) -> Option<i128> {
    if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        return super::pattern_repairs::py_int(&t[2..], 16);
    }
    let v = super::pattern_repairs::py_int(t, 10)?;
    if t.len() > 1 && t[0] == '0' && v != 0 {
        return None;
    }
    Some(v)
}

/// `_witness(asm, first_offset, flag_offset, sum_offset)`; `None`: Python raises `ValueError`.
fn witness(asm: &[char], first_offset: i128, flag_offset: i128, sum_offset: i128) -> Option<bool> {
    let comment = re(r"/\*.*?\*/");
    let spaces = re(r"\s+");
    let lines: Vec<Text> = splitlines(asm)
        .iter()
        .map(|row| {
            let no_comment = sub(&comment, row, &[]);
            let stripped = lstrip(rstrip(&no_comment)).to_vec();
            sub(&spaces, &stripped, &[' '])
        })
        .collect();
    for (i, row) in lines.iter().enumerate() {
        let Some(flag) = fullmatch(&format!(r"(?i:sb) \$zero,\s*({NUM})\((\$\w+)\)"), row, 0) else { continue };
        if int0(group(row, &flag, 1))? != flag_offset {
            continue;
        }
        let before = &lines[i.saturating_sub(4)..i];
        let after = &lines[(i + 1).min(lines.len())..(i + 4).min(lines.len())];
        let mut loads = vec![];
        for item in before {
            if let Some(m) = fullmatch(&format!(r"(?i:lw) (\$\w+),\s*({NUM})\(\$\w+\)"), item, 0) {
                loads.push((group(item, &m, 1).to_vec(), group(item, &m, 2).to_vec()));
            }
        }
        if loads.len() < 2 {
            continue;
        }
        let mut any_first = false;
        for (_, off) in &loads {
            if int0(off)? == first_offset {
                any_first = true;
                break;
            }
        }
        if !any_first {
            continue;
        }
        let mut any_zero = false;
        for (_, off) in &loads {
            if int0(off)? == 0 {
                any_zero = true;
                break;
            }
        }
        if !any_zero {
            continue;
        }
        for (j, item) in after.iter().enumerate() {
            let Some(add) = fullmatch(r"(?i:addu) (\$\w+),\s*(\$\w+),\s*(\$\w+)", item, 0) else { continue };
            let (d, a, b) = (group(item, &add, 1), group(item, &add, 2), group(item, &add, 3));
            if !(loads.iter().any(|(r, _)| r == a) && loads.iter().any(|(r, _)| r == b)) {
                continue;
            }
            let sum = if sum_offset < 0 { format!("-0x{:x}", -sum_offset) } else { format!("0x{sum_offset:x}") };
            let pattern = format!(r"(?i:sw) {},\s*{}\({}\)", esc(d), esc(&cs(&sum)), esc(group(row, &flag, 2)));
            if after[j + 1..].iter().any(|x| fullmatch(&pattern, x, IGNORECASE).is_some()) {
                return Some(true);
            }
        }
    }
    Some(false)
}

/// `variants(source, name, asm)`. `None`: Python raises on an offset such as `010` (`int(.., 0)`): keep the Python.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let ident = IDENT;
    let pattern = r"\{\s*void\s*\*\s*(?P<alias>@I)\s*;\s*\{\s*\{\s*(?P=alias)\s*=\s*(?P<record>@I)\s*;\s*\}\s*\}\s*M2C_FIELD\s*\(\s*(?P=alias)\s*,\s*u8\s*\*\s*,\s*(?P<flag>@N)\s*\)\s*=\s*0[Uu]?\s*;\s*\}\s*\{\s*\{\s*M2C_FIELD\s*\(\s*(?P=record)\s*,\s*s32\s*\*\s*,\s*(?P<dest>@N)\s*\)\s*=\s*\(s32\)\s*\(\s*(?P<expr>M2C_FIELD\s*\(\s*@I\s*,\s*s32\s*\*\s*,\s*(?P<first>@N)\s*\)\s*\+\s*M2C_FIELD\s*\(\s*M2C_FIELD\s*\(\s*@I\s*,\s*void\s*\*\s*\*\s*,\s*(?:0|0x0)\s*\)\s*,\s*s32\s*\*\s*,\s*(?:0|0x0)\s*\))\s*\)\s*;\s*\}\s*\}"
        .replace("@I", ident)
        .replace("@N", NUM);
    if re(r"\btime\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let mut result = vec![];
    for hit in finditer(&re(&pattern), &part.clean, part.opening + 1, part.end) {
        let (first, flag, dest) = (int0(group(&part.clean, &hit, 6))?, int0(group(&part.clean, &hit, 3))?, int0(group(&part.clean, &hit, 4))?);
        if !witness(asm, first, flag, dest)? {
            continue;
        }
        let (es, ee) = super::pattern_repairs::span(&hit, 5);
        let record = group(&part.clean, &hit, 2);
        let mut text = cs("{ s32 time = ");
        text.extend_from_slice(&source[es..ee]);
        text.extend(cs("; M2C_FIELD("));
        text.extend_from_slice(record);
        text.extend(cs(", u8 *, "));
        text.extend_from_slice(group(&part.clean, &hit, 3));
        text.extend(cs(") = 0U; M2C_FIELD("));
        text.extend_from_slice(record);
        text.extend(cs(", s32 *, "));
        text.extend_from_slice(group(&part.clean, &hit, 4));
        text.extend(cs(") = time; }"));
        result.push((cs(FAMILY), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), text)])));
    }
    let _ = py_isspace;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "target_sum_before_flag.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
