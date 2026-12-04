//! narrow_table_byte_offset.py: a narrow extern read at `index * K` bytes, written as pointer arithmetic that scales by
//! the type: the byte-offset cast.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close_paren, finditer, group, re, slice, slice_from, span};
use super::{cs, escape, rx};
use crate::pyre::DOTALL;

type Text = Vec<char>;

const FAMILY: &str = "narrow_table_byte_offset";

fn size(kind: &str) -> u128 {
    match kind {
        "u8" | "s8" | "char" => 1,
        _ => 2,
    }
}

fn kind_of(sym: &[char], text: &[char]) -> Option<String> {
    let sym: String = escape(sym).iter().collect();
    let r = re(&format!(r"\bextern\s+(?:const\s+)?(u8|s8|char|u16|s16|short)\s+{sym}\s*;"));
    let m = r.search(text, 0)?;
    Some(group(text, &m, 1).iter().collect())
}

/// `variants(source, name, header='')`. `None`: an exponent or factor too large for the integer arithmetic here.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let site_re = re(&format!(r"\*\s*\(\s*&\s*({IDENT})\s*\+\s*\("));
    let scale_re = rx(&[&cs(r"^(.+?)\s*(\*|<<)\s*(\d+)\s*$")], DOTALL);
    let tail_re = re(r"\s*\)");
    let mut edits = vec![];
    let mut haystack = source.to_vec();
    haystack.push('\n');
    haystack.extend_from_slice(header);
    for site in finditer(&site_re, &part.clean, part.opening, part.end) {
        let sym = group(&part.clean, &site, 1);
        let kind = kind_of(sym, &haystack);
        let inner_open = site[1].unwrap() - 1;
        let stop = close_paren(&part.clean, inner_open);
        let tail = stop.and_then(|s| tail_re.match_at(slice_from(&part.clean, s), 0));
        let (Some(kind), Some(stop), Some(tail)) = (kind, stop, tail) else { continue };
        let inner = slice(source, inner_open + 1, stop - 1);
        let Some(scale) = scale_re.match_at(inner, 0) else { continue };
        let expr = group(inner, &scale, 1);
        let count = |c: char| expr.iter().filter(|&&x| x == c).count();
        if count('(') != count(')') {
            continue;
        }
        let op = group(inner, &scale, 2);
        let digits = group(inner, &scale, 3);
        if !digits.iter().all(|c| c.is_ascii_digit()) || digits.len() > 18 {
            return None;
        }
        let k: u128 = digits.iter().collect::<String>().parse().unwrap();
        let star = op == ['*'];
        let bytes: u128 = if star {
            k
        } else if k > 100 {
            return None;
        } else {
            1u128 << k
        };
        let pow2 = bytes & bytes.wrapping_sub(1) == 0;
        if bytes <= size(&kind) || (!pow2 && !star) {
            continue;
        }
        let expr_s: String = expr.iter().collect();
        let shifted = if pow2 { format!("{expr_s} << {}", 127 - bytes.leading_zeros()) } else { format!("{expr_s} * {bytes}") };
        let sym_s: String = sym.iter().collect();
        let text: Text = format!("*({kind} *)((u8 *)&{sym_s} + ({shifted}))").chars().collect();
        edits.push((span(&site, 0).0, stop + span(&tail, 0).1, text));
    }
    Some(if edits.is_empty() { vec![] } else { vec![(FAMILY.to_string(), edit(source, &edits))] })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_table_byte_offset.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
