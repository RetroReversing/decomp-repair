//! leaf_frame_repairs.py: a leaf's unused stack frame, and narrow locals the target never sign-extends.
//! `variants(source, name, asm)` answers `None` where Python would raise (a decimal frame size or mask written with a
//! leading zero, `int('08', 0)`, or one beyond 128 bits): keep the Python there.
use super::csource::{blank, find};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, grp, int0, span};
use super::{cs, rx};
use crate::pyre::MULTILINE;

type Text = Vec<char>;
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(p: &str) -> crate::pyre::Regex {
    rx(&[&cs(p)], 0)
}

/// `int(s, 0)` for the digit strings the patterns admit; `Err` when Python raises or the value is huge.
fn int_or_raise(s: &[char]) -> Result<u128, ()> {
    int0(s)?.ok_or(())
}

/// `_frame(asm)`: the frame size when the target opens one and never stores to it or calls, else `None`.
fn frame(asm: &[char]) -> Result<Option<u128>, ()> {
    let Some(opened) = re(r"\baddiu\s+\$sp\s*,\s*\$sp\s*,\s*-(0x[0-9a-fA-F]+|\d+)").search(asm, 0) else { return Ok(None) };
    if re(r"\b(?:sw|sh|sb|sd|swc1|sdc1)\s+\$\w+\s*,\s*-?(?:0x[0-9a-fA-F]+|\d+)?\(\$sp\)").search(asm, 0).is_some()
        || re(r"\bjal\b|\bjalr\b").search(asm, 0).is_some()
    {
        return Ok(None);
    }
    Ok(Some(int_or_raise(grp(asm, &opened, 1).unwrap())?))
}

/// `_masked_past_sign(body, local, sign)`.
fn masked_past_sign(body: &[char], local: &[char], sign: u128) -> Result<bool, ()> {
    let l: String = local.iter().collect();
    let sets = re(&format!(r"(?<![\w.>]){l}\s*(=(?!=)|\+=|-=|\|=|\^=|<<=|>>=|\+\+|--)\s*([^;]*);")).find_all(body);
    let pre = re(&format!(r"(?:\+\+|--)\s*{l}\b")).find_all(body).len();
    if sets.is_empty() && pre == 0 {
        return Ok(false);
    }
    for m in &sets {
        let op = grp(body, m, 1).unwrap();
        let value = grp(body, m, 2).unwrap();
        if op != ['='] {
            return Ok(false);
        }
        let Some(hit) = fullmatch(&[&cs(r".*&\s*\(?\s*(0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\s*\)?\s*")], 0, value) else { return Ok(false) };
        let v = int_or_raise(grp(value, &hit, 1).unwrap())?;
        if v < sign || v >= sign * 2 {
            return Ok(false);
        }
    }
    // a pre-increment is ('pre', ''): op != '=' -> False
    Ok(pre == 0)
}

/// `variants(source, name, asm)`: `[(family, new_source)]`, at most six.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    if asm.is_empty() {
        return Some(vec![]);
    }
    let clean = blank(source);
    let Some(opening) = clean[s0..s1.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + s0) else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return Some(vec![]),
    };
    let body = &clean[opening..end];
    let mut result: Vec<(String, Text)> = vec![];
    let size = frame(asm).ok()?;
    let marker = cs("__repair_frame");
    let has_marker = clean.windows(marker.len()).any(|w| w == &marker[..]);
    if let Some(size) = size {
        if size != 0 && !has_marker {
            let at = opening + 1;
            let mut t = source[..at].to_vec();
            t.extend(cs(&format!("\n    u8 __repair_frame[{size}];")));
            t.extend_from_slice(&source[at..]);
            result.push(("unused_frame_local".to_string(), t));
        }
    }
    for (kind, wide, shift, load) in [("s8", "u8", "0x18", "lb"), ("s16", "u16", "0x10", "lh")] {
        let pat = format!(r"^([ \t]*){kind}\s+({IDENT})\s*;");
        let mut locals = finditer(&rx(&[&cs(&pat)], MULTILINE), body, 0, body.len());
        let sra = re(&format!(r"\bsra\s+\$\w+\s*,\s*\$\w+\s*,\s*{shift}\b")).search(asm, 0).is_some();
        let lw = re(&format!(r"\b{load}\s")).search(asm, 0).is_some();
        if sra || lw {
            let sign = if kind == "s8" { 0x80 } else { 0x8000 };
            let mut kept = vec![];
            for m in locals {
                if masked_past_sign(body, grp(body, &m, 2).unwrap(), sign).ok()? {
                    kept.push(m);
                }
            }
            locals = kept;
        }
        let mut edits = vec![];
        let k = kind.chars().count();
        for m in &locals {
            let at = opening + m[0].unwrap() + (span(m, 1).1 - span(m, 1).0);
            edits.push(at);
            let mut t = source[..at].to_vec();
            t.extend(cs(wide));
            t.extend_from_slice(&source[at + k..]);
            result.push(("unsigned_narrow_local".to_string(), t));
        }
        if edits.len() > 1 {
            let mut t = source.to_vec();
            for &at in edits.iter().rev() {
                let mut n = t[..at].to_vec();
                n.extend(cs(wide));
                n.extend_from_slice(&t[(at + k).min(t.len())..]);
                t = n;
            }
            result.push(("unsigned_narrow_local".to_string(), t));
        }
    }
    result.truncate(6);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "leaf_frame_repairs.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
