//! measured_case_float_sign.py: exchange two case-local float signs when the MIPS diff shows the reverse pair.
//! Domain: a hex or float literal with a non-ASCII digit (Python's `int`/`float` accept them) or a high word of more than
//! 16 hex digits makes `variants` answer `None` (keep the Python), when it is reached.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, slice, Edit};
use super::wave3_m_util::{fullmatch, grp, span};
use super::{cs, escape, rx};
use crate::pyre::IGNORECASE;

type Text = Vec<char>;
type Row = (Text, Text, Text);

const FAMILY: &str = "measured_case_float_sign";

fn hexval(t: &[char]) -> Option<u128> {
    if t.len() > 16 || !t.iter().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    Some(u128::from_str_radix(&t.iter().collect::<String>(), 16).unwrap())
}

/// `_observed_pair(rows)`: the two float bit patterns the diff swaps; `Err(())` for the `None` domain; empty for no pair.
fn observed_pair(rows: &[Row]) -> Result<Vec<u128>, ()> {
    let high = |t: &[char]| fullmatch(&[&cs(r"lui\s+(\$\w+),\s*0x([\da-fA-F]+)")], 0, t);
    let mut changes: Vec<(u128, u128)> = vec![];
    let n = rows.len().saturating_sub(2);
    for index in 0..n {
        let (kind, target, candidate) = &rows[index];
        if *kind != cs("i") {
            continue;
        }
        let (Some(left), Some(right)) = (high(target), high(candidate)) else { continue };
        let (l1, r1) = (grp(target, &left, 1).unwrap(), grp(candidate, &right, 1).unwrap());
        let (l2, r2) = (grp(target, &left, 2).unwrap(), grp(candidate, &right, 2).unwrap());
        if l2.iter().chain(r2).any(|c| !c.is_ascii()) {
            return Err(());
        }
        let (Some(a), Some(b)) = (hexval(l2), hexval(r2)) else { return Err(()) };
        if l1 != r1 || a ^ b != 0x8000 {
            continue;
        }
        let after = &rows[index + 1..index + 3];
        if after.iter().any(|(m, x, y)| *m != cs(" ") || x != y) {
            continue;
        }
        let reg: String = escape(l1).iter().collect();
        let lo = fullmatch(&[&cs(&format!(r"ori\s+{reg},\s*{reg},\s*0x([\da-fA-F]+)"))], 0, &after[0].1);
        let Some(lo) = lo else { continue };
        if fullmatch(&[&cs(&format!(r"mtc1\s+{reg},\s*\$f\w+"))], 0, &after[1].1).is_none() {
            continue;
        }
        let g = grp(&after[0].1, &lo, 1).unwrap();
        let Some(low) = hexval(g) else { return Err(()) };
        changes.push((a << 16 | low, b << 16 | low));
    }
    if changes.len() != 2 || changes[0] != (changes[1].1, changes[1].0) {
        return Ok(vec![]);
    }
    Ok(vec![changes[0].0, changes[0].1])
}

/// `variants(source, name, rows)`; `None`: see the domain note at the top.
pub fn variants(source: &[char], name: &[char], rows: &[Row]) -> Option<Vec<(Text, Text)>> {
    let observed = observed_pair(rows).ok()?;
    if observed.is_empty() {
        return Some(vec![]);
    }
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let arm_re = rx(
        &[&cs(&format!(
            r"\bcase\s+(?:0[xX][\da-fA-F]+|\d+)\s*:\s*({IDENT})\s*=\s*(-?(?:(?:\d+\.\d*|\.\d+)(?:e[+-]?\d+)?|\d+e[+-]?\d+)f)\s*;"
        ))],
        IGNORECASE,
    );
    let mut pairs: Vec<Vec<Edit>> = vec![];
    for sw in finditer(&re(r"\bswitch\s*\("), clean, part.opening, part.end) {
        let Some(condition_end) = close_paren(clean, sw[1].unwrap() - 1) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice(clean, condition_end, clean.len()), 0) else { continue };
        let opening = condition_end + brace[1].unwrap() - 1;
        let Some(end) = close(clean, opening, '{', '}') else { continue };
        let mut by_name: Vec<(Text, Vec<(u128, Vec<Option<usize>>)>)> = vec![];
        for arm in finditer(&arm_re, clean, opening + 1, end.saturating_sub(1)) {
            let preceding = slice(clean, opening + 1, arm[0].unwrap());
            if preceding.iter().filter(|&&c| c == '{').count() != preceding.iter().filter(|&&c| c == '}').count() {
                continue;
            }
            let lit = grp(clean, &arm, 2).unwrap();
            let digits = &lit[..lit.len() - 1];
            if !digits.iter().all(|c| c.is_ascii()) {
                return None;
            }
            let Ok(value) = digits.iter().collect::<String>().parse::<f64>() else { return None };
            let single = value as f32;
            if single.is_infinite() && value.is_finite() {
                continue;
            }
            let bits = single.to_bits() as u128;
            if observed.contains(&bits) {
                let key = grp(clean, &arm, 1).unwrap().to_vec();
                match by_name.iter_mut().find(|(k, _)| *k == key) {
                    Some((_, v)) => v.push((bits, arm)),
                    None => by_name.push((key, vec![(bits, arm)])),
                }
            }
        }
        for (_, sites) in &by_name {
            let mut set: Vec<u128> = sites.iter().map(|s| s.0).collect();
            set.sort();
            set.dedup();
            let mut want = observed.clone();
            want.sort();
            if sites.len() == 2 && set == want {
                pairs.push(
                    sites
                        .iter()
                        .map(|(_, arm)| {
                            let (s, e) = span(arm, 2);
                            let lit = grp(clean, arm, 2).unwrap();
                            let rep: Text = if lit[0] == '-' { lit[1..].to_vec() } else { let mut v = cs("-"); v.extend_from_slice(lit); v };
                            (s, e, rep)
                        })
                        .collect(),
                );
            }
        }
    }
    if pairs.len() == 1 {
        Some(vec![(cs(FAMILY), edit(source, &pairs[0]))])
    } else {
        Some(vec![])
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_case_float_sign.variants" => {
            let rows: Vec<Row> = items(a[2]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(r) = variants(&text(a[0]), &text(a[1]), &rows) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
