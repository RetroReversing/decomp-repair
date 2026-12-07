//! operand_focus.py: advisory literal-offset overlap for operand repairs.
use super::{cs, rx};
use std::collections::BTreeSet;

/// Python's `int(text, 16 if '0x' in text else 10)` for a regex hit `-?(?:0x[0-9a-fA-F]+|\d+)`.
/// `None` (left to the Python): non-ASCII digits or a value beyond 128 bits.
fn parse(t: &[char]) -> Option<i128> {
    if t.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let s: String = t.iter().collect();
    let (neg, body) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, &s[..]),
    };
    let v = if let Some(h) = body.strip_prefix("0x") { i128::from_str_radix(h, 16).ok()? } else { body.parse::<i128>().ok()? };
    Some(if neg { -v } else { v })
}

/// `offsets(rows)`: `rows` is `None` for a falsy argument, else each row is `Some(parts)` when it is a list/tuple of
/// exactly three strings (`parts`), `None` for any other row (Python then returns the empty set).
pub fn offsets(rows: &[Option<Vec<Vec<char>>>]) -> Option<BTreeSet<i128>> {
    let pat = rx(&[&cs(r"(?<![\w])(-?(?:0x[\da-fA-F]+|\d+))\(")], 0);
    let mut result = BTreeSet::new();
    for row in rows {
        let parts = match row {
            Some(p) => p,
            None => return Some(BTreeSet::new()),
        };
        if parts[0] == [' '] {
            continue;
        }
        for t in &parts[1..] {
            for m in pat.find_all(t) {
                result.insert(parse(&t[m[2].unwrap()..m[3].unwrap()])?);
            }
        }
    }
    Some(result)
}

pub fn weight(t: &[char], evidence: &BTreeSet<i128>) -> Option<usize> {
    let pat = rx(&[&cs(r"\+\s*\(?\s*(0x[\da-fA-F]+|\d+)\b")], 0);
    let mut numbers = BTreeSet::new();
    for m in pat.find_all(t) {
        numbers.insert(parse(&t[m[2].unwrap()..m[3].unwrap()])?);
    }
    Some(numbers.intersection(evidence).count())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "operand_focus.offsets" => {
            let rows: Vec<Option<Vec<Vec<char>>>> = if a[0] == "none" {
                vec![]
            } else {
                items(a[0])
                    .iter()
                    .map(|r| {
                        if !r.starts_with('[') {
                            return None;
                        }
                        let parts = items(r);
                        if parts.len() != 3 || parts.iter().any(|p| *p == "none" || p.starts_with('[')) {
                            return None;
                        }
                        Some(parts.iter().map(|p| text(p)).collect())
                    })
                    .collect()
            };
            Some(offsets(&rows).map_or("ni".into(), |s| wire_set(&s.into_iter().collect::<Vec<_>>(), |x| x.to_string())))
        }
        "operand_focus.weight" => {
            let ev: Option<BTreeSet<i128>> = items(a[1]).iter().map(|x| x.parse::<i128>().ok()).collect();
            let ev = ev?;
            Some(weight(&text(a[0]), &ev).map_or("ni".into(), i))
        }
        _ => None,
    }
}
