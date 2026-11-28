//! target_constant_repairs.py: constants the target's instructions use in place of the ones in borrowed C.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, py_int, re, re_m, slice, span};
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "target_constant";

/// `int(text, 0)` for `-?(0x[0-9a-fA-F]+|\d+)`. `Err`: Python raises (leading zero decimal, nonzero) or the value is beyond
/// 128 bits (the port leaves it to Python).
fn int0(t: &[char]) -> Result<i128, ()> {
    let (neg, t) = if t.first() == Some(&'-') { (true, &t[1..]) } else { (false, t) };
    let v = if t.len() > 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
        py_int(&t[2..], 16).ok_or(())?
    } else {
        if t.len() > 1 && t[0] == '0' && t.iter().any(|&c| c != '0') {
            return Err(());
        }
        py_int(t, 10).ok_or(())?
    };
    Ok(if neg { -v } else { v })
}

/// `immediates(asm)`: the target's immediate operands in order. `None`: Python raises or the number is huge.
pub fn immediates(asm: &[char]) -> Option<Vec<i128>> {
    let r = re_m(r"\b(addiu|addi|ori|andi|xori|slti|sltiu|daddiu)\s+\$(\w+)\s*,\s*\$(\w+)\s*,\s*(-?(?:0x[0-9a-fA-F]+|\d+))\s*$");
    let mut found = vec![];
    for m in finditer(&r, asm, 0, asm.len()) {
        let (a, b) = (group(asm, &m, 2), group(asm, &m, 3));
        if a == ['s', 'p'] || b == ['s', 'p'] {
            continue;
        }
        found.push(int0(group(asm, &m, 4)).ok()?);
    }
    Some(found)
}

fn dedup(v: impl Iterator<Item = i128>) -> Vec<i128> {
    let mut out: Vec<i128> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

/// `variants(source, name, asm)`. `None`: Python's `int(.., 0)` raises (`010`) or a number is beyond 128 bits.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let opening = slice(&clean, sp.0, sp.1).iter().position(|&c| c == '{').map(|p| p + sp.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return Some(vec![]) };
    let targets = immediates(asm)?;
    if targets.is_empty() {
        return Some(vec![]);
    }
    let literal = re(r"(?<![\w.])(?<![eE][-+])(0[xX][0-9a-fA-F]+|\d+)([uUlL]*)(?![\w.])");
    let literals = finditer(&literal, &clean, opening, end);
    let mut values = vec![];
    for m in &literals {
        values.push(int0(group(&clean, m, 1)).ok()?);
    }
    let have = |v: i128| targets.contains(&v) || targets.contains(&-v);
    let missing = dedup(values.iter().copied().filter(|&v| !have(v) && v > 1));
    let extra = dedup(targets.iter().copied().filter(|t| !values.contains(t) && !values.contains(&-t) && *t > 1));
    if missing.is_empty() || missing.len() != extra.len() || missing.len() > 8 {
        return Some(vec![]);
    }
    let mut sorted_missing = missing.clone();
    sorted_missing.sort();
    let mut sorted_extra = extra.clone();
    sorted_extra.sort();
    let mut result: Vec<(Text, Text)> = vec![];
    for pairs in [sorted_missing.iter().zip(sorted_extra.iter()).collect::<Vec<_>>(), missing.iter().zip(extra.iter()).collect::<Vec<_>>()] {
        let mut text = source.to_vec();
        for (m, value) in literals.iter().zip(values.iter()).rev() {
            let Some((_, new)) = pairs.iter().find(|(k, _)| **k == *value) else { continue };
            let digits = group(&clean, m, 1);
            let hex = digits.len() >= 2 && digits[0] == '0' && (digits[1] == 'x' || digits[1] == 'X');
            let mut written = cs(&if hex { format!("0x{:X}", **new) } else { format!("{}", **new) });
            written.extend_from_slice(group(&clean, m, 2));
            let (s, e) = span(m, 0);
            let mut t = text[..s].to_vec();
            t.extend(written);
            t.extend_from_slice(&text[e..]);
            text = t;
        }
        if text != source && !result.iter().any(|(_, t)| *t == text) {
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "target_constant_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        "target_constant_repairs.immediates" => Some(match immediates(&text(a[0])) {
            Some(v) => list(&v, |x| x.to_string()),
            None => "ni".into(),
        }),
        _ => None,
    }
}
