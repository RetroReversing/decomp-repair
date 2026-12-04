//! float_register_argument_repairs.py: a float constant the target loads into `$f12` for a callee m2c declared without
//! parameters; the prototype gains an `f32` and each call passes the constant. `variants(source, name, asm, flags)` returns
//! `[(family, new_source)]`. `None` (`ni`): a literal the Python reads with `int(text, 0)` raises (a leading-zero decimal)
//! or exceeds 128 bits.
use super::csource::{blank, find};
use super::float_bit_argument_repairs::float_text;
use super::mips_returns::instructions;
use super::pattern_repairs::{close_paren, finditer, group, lstrip, re, re_m, rstrip, slice, slice_from};
use super::{cs, escape};
use crate::pyre::Regex;

type Text = Vec<char>;
const FAMILY: &str = "float_register_argument";
const IDENT: &str = r"[A-Za-z_]\w*";
const WINDOW: i64 = 12;

/// `int(text, 0)` for `0[xX]hex+|\d+`; `None` when Python raises or the value exceeds 128 bits.
fn int0(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
        return u128::from_str_radix(h, 16).ok();
    }
    let v = s.parse::<u128>().ok()?;
    if s.len() > 1 && s.starts_with('0') && v != 0 {
        return None;
    }
    Some(v)
}

fn full(re: &Regex, row: &[char]) -> Option<Vec<Option<usize>>> {
    re.match_at(row, 0).filter(|c| c[1] == Some(row.len()))
}

/// `float_calls(asm)`: `{callee: [bits of the constant put in $f12 before each call, or None]}` in first-call order.
pub fn float_calls(asm: &[char]) -> Option<Vec<(Text, Vec<Option<u128>>)>> {
    let rows = instructions(asm);
    let lui = re(r"lui\s+\$(\w+),\s*(?:\(\s*(0[xX][0-9a-fA-F]+)\s*>>\s*16\s*\)|(0[xX][0-9a-fA-F]+|\d+))$");
    let ori = re(r"ori\s+\$(\w+),\s*\$(\w+),\s*(?:\(\s*(0[xX][0-9a-fA-F]+)\s*&\s*0[xX][fF]+\s*\)|(0[xX][0-9a-fA-F]+|\d+))$");
    let mtc1 = re(r"mtc1\s+\$(\w+),\s*\$(?:f12|fa0)$");
    let jal = re(&format!(r"jal\s+({IDENT})$"));
    let mut found: Vec<(Text, Vec<Option<u128>>)> = vec![];
    for (index, row) in rows.iter().enumerate() {
        let Some(call) = full(&jal, row) else { continue };
        let mut bits: Option<u128> = None;
        let mut at = index as i64 + 1;
        while at > (index as i64 - WINDOW).max(-1) {
            let cur = at;
            at -= 1;
            if cur as usize >= rows.len() {
                continue;
            }
            if full(&jal, &rows[cur as usize]).is_some() && cur != index as i64 {
                break;
            }
            let Some(mv) = full(&mtc1, &rows[cur as usize]) else { continue };
            let register = group(&rows[cur as usize], &mv, 1).to_vec();
            let mut low: u128 = 0;
            let mut back = cur - 1;
            while back > (cur - WINDOW).max(-1) {
                let r = &rows[back as usize];
                back -= 1;
                if let Some(o) = full(&ori, r) {
                    if group(r, &o, 1) == register.as_slice() && group(r, &o, 2) == register.as_slice() {
                        low = if o[6].is_some() { int0(group(r, &o, 3))? & 0xFFFF } else { int0(group(r, &o, 4))? };
                        continue;
                    }
                }
                if let Some(l) = full(&lui, r) {
                    if group(r, &l, 1) == register.as_slice() {
                        bits = Some(if l[4].is_some() {
                            ((int0(group(r, &l, 2))? >> 16) << 16) | low
                        } else {
                            int0(group(r, &l, 3))?.checked_mul(1 << 16)? | low
                        });
                        break;
                    }
                }
            }
            break;
        }
        let callee = group(row, &call, 1).to_vec();
        match found.iter_mut().find(|e| e.0 == callee) {
            Some(e) => e.1.push(bits),
            None => found.push((callee, vec![bits])),
        }
    }
    Some(found)
}

fn find_sub(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return Some(from);
    }
    (from..hay.len().checked_sub(needle.len())? + 1).find(|&i| hay[i..i + needle.len()] == *needle)
}

pub fn variants(source: &[char], name: &[char], asm: &[char], flags: &[Text]) -> Option<Vec<(String, Text)>> {
    if !flags.is_empty() && !flags.iter().any(|f| f.iter().copied().eq("-mgp32".chars()) || f.iter().copied().eq("-mabi=32".chars())) {
        return Some(vec![]);
    }
    let constants: Vec<(Text, Vec<u128>)> =
        float_calls(asm)?.into_iter().filter(|(_, b)| !b.is_empty() && b.iter().all(|x| x.is_some())).map(|(c, b)| (c, b.into_iter().map(|x| x.unwrap()).collect())).collect();
    let span = find(source, name);
    let (Some(span), false) = (span, constants.is_empty()) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_sub(slice(&clean, 0, span.1), &['{'], span.0) else { return Some(vec![]) };
    let mut result = vec![];
    for (callee, bits) in &constants {
        let texts: Vec<Option<String>> = bits.iter().map(|&b| float_text(b)).collect();
        if callee.as_slice() == name || texts.iter().any(|t| t.is_none()) {
            continue;
        }
        let ce: String = escape(callee).iter().collect();
        let proto_re = re_m(&format!(r"^[ \t]*(?:extern\s+)?(?:{IDENT}[\s*]+)+{ce}\s*\(\s*(?:void)?\s*\)\s*;"));
        let prototypes: Vec<(usize, usize)> =
            finditer(&proto_re, &clean, 0, clean.len()).iter().map(|h| (h[0].unwrap(), h[1].unwrap())).filter(|h| !(span.0 <= h.0 && h.0 < span.1)).collect();
        let mut calls: Option<Vec<(usize, usize)>> = Some(vec![]);
        let region = slice(&clean, opening, span.1);
        for hit in finditer(&re(&format!(r"(?<![\w.>]){ce}\s*\(")), region, 0, region.len()) {
            let start = opening + hit[1].unwrap() - 1;
            let end = close_paren(&clean, start);
            let ok = match end {
                Some(e) if e > 0 => {
                    let inner = lstrip(rstrip(slice(&clean, start + 1, e - 1)));
                    inner.is_empty() || inner.iter().copied().eq("void".chars())
                }
                _ => false,
            };
            if !ok {
                calls = None;
                break;
            }
            calls.as_mut().unwrap().push((start, end.unwrap()));
        }
        let Some(calls) = calls else { continue };
        if prototypes.len() != 1 || calls.is_empty() || calls.len() != texts.len() {
            continue;
        }
        let mut edits: Vec<(usize, usize, Text)> =
            calls.iter().zip(&texts).map(|(&(start, end), t)| (start + 1, end - 1, cs(t.as_ref().unwrap()))).collect();
        let proto = prototypes[0];
        let inside = find_sub(slice(source, proto.0, proto.1), callee, 0)?;
        let parenthesis = find_sub(source, &['('], proto.0 + inside)?;
        let closing = find_sub(source, &[')'], parenthesis)?;
        edits.push((parenthesis + 1, closing, cs("f32")));
        edits.sort();
        let mut text = source.to_vec();
        for (a, b, replacement) in edits.iter().rev() {
            let mut out = slice(&text, 0, *a).to_vec();
            out.extend_from_slice(replacement);
            out.extend_from_slice(slice_from(&text, *b));
            text = out;
        }
        result.push((FAMILY.to_string(), text));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_register_argument_repairs.float_calls" => Some(match float_calls(&text(a[0])) {
            Some(v) => list(&v, |(k, bits)| format!("[{},{}]", s(k), list(bits, |b| b.map_or("none".to_string(), |x| x.to_string())))),
            None => "ni".into(),
        }),
        "float_register_argument_repairs.variants" => {
            let flags: Vec<Text> = items(a[3]).into_iter().map(text).collect();
            Some(match variants(&text(a[0]), &text(a[1]), &text(a[2]), &flags) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
