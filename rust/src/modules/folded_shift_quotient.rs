//! folded_shift_quotient.py: m2c's `x / 192` where the target shifts first: `(x >> 3) / 24`. `variants` answers `None`
//! (dispatch `ni`) where Python raises (a literal such as `010` for `int(text, 0)`) or its integers outgrow 128 bits.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{re, slice};
use super::shifted_dividend_remainder::{mixed, number, raised, reset_raised, spans, top, unwrapped};
use super::wave3_m_util::{fullmatch, int0, strip};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "folded_shift_quotient";
const LIMIT: usize = 8;

/// `_shifts(asm)`: right-shift amounts (below 31); `Err` where Python raises.
fn shifts(asm: &[char]) -> Result<Option<BTreeSet<u128>>, ()> {
    if asm.is_empty() {
        return Ok(None);
    }
    let mut out = BTreeSet::new();
    for hit in re(r"\bsr[al]\s+\$?\w+\s*,\s*\$?\w+\s*,\s*(0x[0-9a-fA-F]+|\d+)").find_all(asm) {
        let v = int0(&asm[hit[2].unwrap()..hit[3].unwrap()])?.ok_or(())?;
        if v < 31 {
            out.insert(v);
        }
    }
    Ok(Some(out))
}

pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    reset_raised();
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if !part.body().contains(&'/') {
        return Some(vec![]);
    }
    let shifts = shifts(asm).ok()?;
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<(usize, usize)> = vec![];
    let plain = format!(r"{IDENT}(?:\(\))?");
    let call = format!(r"{IDENT}\s*\(.*\)");
    for (start, stop) in spans(&part.clean, part.opening, part.end) {
        let text = slice(&part.clean, start, stop);
        let places = top(text, "/");
        if places.len() != 1 || mixed(text) || !top(text, "*").is_empty() || !top(text, "-").is_empty() || !top(text, ">>").is_empty() {
            continue;
        }
        let divisor = number(strip(&text[places[0] + 1..]));
        if raised() {
            return None;
        }
        let divisor = match divisor {
            Some(d) if d >= 6 && !seen.contains(&(start, stop)) => d,
            _ => continue,
        };
        seen.push((start, stop));
        let mut dividend = strip(slice(source, start, start + places[0])).to_vec();
        if fullmatch(&[&cs(&plain)], 0, &dividend).is_none() && unwrapped(&dividend) == dividend && fullmatch(&[&cs(&call)], 16, &dividend).is_none() {
            let mut d = vec!['('];
            d.extend(dividend);
            d.push(')');
            dividend = d;
        }
        let mut k = 1u32;
        while divisor % (1u128 << k) == 0 {
            let rest = divisor >> k;
            if rest & (rest - 1) != 0 && shifts.as_ref().is_none_or(|s| s.contains(&(k as u128))) {
                let mut r = vec!['('];
                r.extend(dividend.iter());
                r.extend(cs(&format!(" >> {k}) / {rest}")));
                out.push((FAMILY.to_string(), edit(source, &[(start, stop, r)])));
            }
            k += 1;
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "folded_shift_quotient.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
