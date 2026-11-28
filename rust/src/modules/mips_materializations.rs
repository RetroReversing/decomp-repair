//! mips_materializations.py: counts of explicit adjacent full-address constructions (`lui` + `addiu`/`ori`) for repair advice.
//! Hub API: `number(text)` and `addresses(rows, side)`.
use super::symbols::{auto_address, auto_name_rx};
use super::{cs, rx};
use crate::pyre::Regex;
use std::sync::OnceLock;

macro_rules! regex {
    ($name:ident, $pat:expr) => {
        fn $name() -> &'static Regex {
            static R: OnceLock<Regex> = OnceLock::new();
            R.get_or_init(|| rx(&[&cs($pat)], 0))
        }
    };
}
regex!(re_lui, r"lui\s+(\$\w+),\s*(.+)\Z");
regex!(re_low, r"(addiu|ori)\s+(\$\w+),\s*(\$\w+),\s*(.+)\Z");
regex!(re_hi, r"%hi\((\w+)\)\Z");
regex!(re_imm, r"(-?(?:0[xX][0-9a-fA-F]+|\d+))\Z");

/// Python's `REG` and `IMM` documented for callers: `REG = r'(\$\w+)'`, `IMM = r'(-?(?:0[xX][0-9a-fA-F]+|\d+))'`.
pub const REG: &str = r"(\$\w+)";
pub const IMM: &str = r"(-?(?:0[xX][0-9a-fA-F]+|\d+))";

/// `number(text)`: `int(text, 16 if '0x' in text.lower() else 10)` for a text `IMM` matched. `None`: a non-ASCII digit
/// (Python's `int` reads it) or a magnitude of 2^100 and over (beyond this port's integers): keep the Python.
pub fn number(text: &[char]) -> Option<i128> {
    let v = number_saturating(text)?;
    if v.abs() >= 1 << 100 { None } else { Some(v) }
}

/// `number` with magnitudes of 2^100 and over saturated to +-2^100: every range check `addresses` makes fails them alike.
fn number_saturating(text: &[char]) -> Option<i128> {
    if text.iter().any(|c| !c.is_ascii()) {
        return None;
    }
    let (neg, body) = match text.first() {
        Some('-') => (true, &text[1..]),
        _ => (false, text),
    };
    let hex = text.iter().collect::<String>().to_lowercase().contains("0x");
    let digits: &[char] = if hex && body.len() >= 2 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') { &body[2..] } else { body };
    let base = if hex { 16 } else { 10 };
    let limit: i128 = 1 << 100;
    let mut v: i128 = 0;
    for c in digits {
        let d = c.to_digit(base)? as i128;
        v = (v * base as i128 + d).min(limit);
    }
    Some(if neg { -v } else { v })
}

/// `addresses(rows, side)`: `{address: count}` as `(address, count)` in first-seen order, over the `side`-th column of the
/// 3-column rows. Rows that do not have exactly 3 columns, or an empty `side` cell, are skipped as in Python.
/// `None`: `side` is outside -3..=2 and a 3-column row exists (Python's `IndexError`), or a non-ASCII digit.
pub fn addresses(rows: &[Vec<Vec<char>>], side: i64) -> Option<Vec<(i128, i64)>> {
    let mut instructions: Vec<&Vec<char>> = vec![];
    for r in rows.iter().filter(|r| r.len() == 3) {
        if !(-3..=2).contains(&side) {
            return None;
        }
        let cell = &r[((side + 3) % 3) as usize];
        if !cell.is_empty() {
            instructions.push(cell);
        }
    }
    let auto = auto_name_rx();
    let mut found: Vec<(i128, i64)> = vec![];
    let mut bump = |k: i128| match found.iter_mut().find(|e| e.0 == k) {
        Some(e) => e.1 += 1,
        None => found.push((k, 1)),
    };
    for w in instructions.windows(2) {
        let (high, low) = (w[0], w[1]);
        let a = match re_lui().match_at(high, 0) {
            Some(a) => a,
            None => continue,
        };
        let b = match re_low().match_at(low, 0) {
            Some(b) => b,
            None => continue,
        };
        let g = |t: &[char], m: &[Option<usize>], k: usize| t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        let (a1, a2) = (g(high, &a, 1), g(high, &a, 2));
        let (b1, b2, b3, b4) = (g(low, &b, 1), g(low, &b, 2), g(low, &b, 3), g(low, &b, 4));
        if a1 != b2 || a1 != b3 {
            continue;
        }
        if let Some(s) = re_hi().match_at(&a2, 0) {
            let sym: String = g(&a2, &s, 1).iter().collect();
            if let Some(value) = auto_address(&auto, &sym) {
                let mut want = cs("%lo(");
                want.extend(sym.chars());
                want.push(')');
                if b1 == cs("addiu") && b4 == want {
                    bump(value);
                }
            }
        } else if re_imm().match_at(&a2, 0).is_some() && re_imm().match_at(&b4, 0).is_some() {
            let (hi, lo) = (number_saturating(&a2)?, number_saturating(&b4)?);
            if !(0..=65535).contains(&hi) || !(-32768..=65535).contains(&lo) {
                continue;
            }
            let value = if b1 == cs("addiu") {
                (hi << 16) + if lo < 32768 { lo } else { lo - 65536 }
            } else {
                if lo < 0 {
                    continue;
                }
                (hi << 16) | lo
            };
            bump(value & 0xffff_ffff);
        }
    }
    Some(found)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mips_materializations.number" => Some(number(&text(a[0])).map_or("ni".into(), i)),
        "mips_materializations.addresses" => {
            let rows: Vec<Vec<Vec<char>>> = items(a[0]).iter().map(|r| items(r).iter().map(|c| text(c)).collect()).collect();
            Some(addresses(&rows, int(a[1]) as i64).map_or("ni".into(), |v| list(&v, |(k, c)| format!("[{k},{c}]"))))
        }
        _ => None,
    }
}
