//! narrow_shift_mask.py: a right shift of a narrow (`u8`/`u16`) variable masked to the bits it can have.
//! Domain: a mask literal `int(x, 0)` refuses (a decimal with a leading zero) or one beyond 128 bits, or a shift count
//! that is a non-ASCII digit string, answers `None` (keep the Python).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::wave3_m_util::int0;
use super::{cs, escape};

const FAMILY: &str = "narrow_shift_mask";
const LIMIT: usize = 8;

type Text = Vec<char>;

/// `variants(source, name)`; `None` is "keep the Python".
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let mask_rx = re(r"\s*&\s*(0[xX][0-9a-fA-F]+|\d+)\b");
    let open_rx = re(r"[(=,]\s*$");
    let close_rx = re(r"\s*[);,\]]");
    let decl_rx = re(r"\b(u8|u16|unsigned\s+char|unsigned\s+short)\s+([^;()]+);");
    let ws = re(r"\s+");
    let item_rx = re(&format!(r"\s*({IDENT})\s*(?:=|$)"));
    let mut narrow: Vec<(Text, i64)> = vec![];
    for m in finditer(&decl_rx, clean, part.opening, part.end) {
        let norm: String = super::csource::sub(&ws, group(clean, &m, 1), &[' ']).iter().collect();
        let width = match norm.as_str() { "u8" | "unsigned char" => 8, _ => 16 };
        for item in group(clean, &m, 2).split(|&c| c == ',') {
            if let Some(v) = item_rx.match_at(item, 0) {
                let v = group(item, &v, 1).to_vec();
                match narrow.iter_mut().find(|e| e.0 == v) { Some(e) => e.1 = width, None => narrow.push((v, width)) }
            }
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    for (var, width) in &narrow {
        let shift_rx = re(&format!(r"\(\s*{}\s*>>\s*(\d+)\s*\)", escape(var).iter().collect::<String>()));
        for m in shift_rx.find_all(&clean[..part.end.min(clean.len())]) {
            let (ms, me) = span(&m, 0);
            if ms < part.opening { continue; }
            let kt = group(clean, &m, 1);
            let k: i64 = if kt.iter().all(|c| c.is_ascii_digit()) {
                kt.iter().fold(0i64, |a, c| a.saturating_mul(10).saturating_add(*c as i64 - 48))
            } else { return None };
            if !(0 < k && k < *width) { continue; }
            let shift = &source[ms..me];
            let join = |parts: &[&[char]]| -> Text { parts.iter().flat_map(|p| p.iter().copied()).collect() };
            if let Some(masked) = mask_rx.match_at(clean, me) {
                let bits = int0(group(clean, &masked, 1)).ok()??;
                let whole = open_rx.search(&clean[..ms], 0).is_some() && close_rx.match_at(clean, masked[1].unwrap()).is_some();
                if whole && bits & bits.wrapping_add(1) == 0 && bits != u128::MAX {
                    out.push((FAMILY.to_string(), edit(source, &[(ms, masked[1].unwrap(), join(&[shift, &cs(&format!(" % {}", bits + 1))]))])));
                }
                continue;
            }
            let mask: i64 = (1i64 << (*width - k)) - 1;
            out.push((FAMILY.to_string(), edit(source, &[(ms, me, join(&[&cs("("), shift, &cs(&format!(" & 0x{mask:X})"))]))])));
            out.push((FAMILY.to_string(), edit(source, &[(ms, me, join(&[&cs("("), shift, &cs(&format!(" % {})", mask + 1))]))])));
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_shift_mask.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
