//! masked_range_equalities.py: a byte's range test written as the game's masked equality chain.
//! `None` (keep the Python): a range bound beyond 128 bits (Python's big integers).
use super::csource::strip;
use super::float_arm_roles::body_of;
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{finditer, re, re_m, slice};
use super::wave3_m_util::grp;
use super::cs;

type Text = Vec<char>;
const FAMILY: &str = "masked_range_equality_chain";
const LIMIT: usize = 2;
const NUMBER: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const MAX_SPAN: u128 = 4;

fn value(t: &[char]) -> Option<u128> {
    let s: String = t.iter().collect();
    if s.len() >= 2 && s[..2].eq_ignore_ascii_case("0x") { u128::from_str_radix(&s[2..], 16).ok() } else { s.parse().ok() }
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((clean, opening, end)) = body_of(source, name) else { return Some(vec![]) };
    let region: Text = slice(&clean, opening, end).to_vec();
    let decl_re = re_m(&format!(r"^([ \t]*)(?:s8|u8|char|signed char|unsigned char)\s+({IDENT})\s*;"));
    let mut result: Vec<(String, Text)> = vec![];
    for decl in finditer(&decl_re, &region, 0, region.len()) {
        let var: String = grp(&region, &decl, 2).unwrap().iter().collect();
        let ranges = finditer(&re(&format!(r"\(\s*\(\s*u32\s*\)\s*\(\s*{var}\s*-\s*({NUMBER})\s*\)\s*<\s*({NUMBER})[uU]?\s*\)")), &region, 0, region.len());
        let masked = finditer(&re(&format!(r"\(\s*\(?\s*{var}\s*&\s*0[xX][fF][fF]\s*\)\s*==\s*({NUMBER})\s*\)")), &region, 0, region.len());
        if ranges.len() != 1 || masked.is_empty() { continue; }
        let r0 = &ranges[0];
        let low = value(grp(&region, r0, 1).unwrap())?;
        let span = value(grp(&region, r0, 2).unwrap())?;
        let mut big = false;
        for m in &masked { if value(grp(&region, m, 1).unwrap())? >= 128 { big = true; } }
        if !(2..=MAX_SPAN).contains(&span) || low + span > 128 || big { continue; }
        let parts: Vec<String> = (0..span).map(|i| {
            let v = low + i;
            let lit = if v > 9 { format!("0x{:X}", v) } else { v.to_string() };
            format!("(({var} & 0xFF) == {lit})")
        }).collect();
        let chain = parts.join(" || ");
        let mut edits: Vec<(usize, usize, Text)> = vec![(opening + r0[0].unwrap(), opening + r0[1].unwrap(), cs(&chain))];
        let whole = grp(&region, &decl, 0).unwrap();
        let first: Text = whole.split(|&c| crate::scan::py_isspace(c)).find(|w| !w.is_empty()).unwrap_or(&[]).to_vec();
        let first: String = first.iter().collect();
        if matches!(first.as_str(), "s8" | "char" | "signed") {
            let rep = super::wave3_m_util::sub(&re(r"\b(?:s8|signed char|char)\b"), &cs("u8"), whole, 1);
            edits.push((opening + decl[0].unwrap(), opening + decl[1].unwrap(), rep));
        }
        edits.sort();
        let mut out = source.to_vec();
        for (x, y, new) in edits.into_iter().rev() {
            let mut o = out[..x.min(out.len())].to_vec();
            o.extend(new);
            o.extend_from_slice(if y <= out.len() { &out[y..] } else { &[] });
            out = o;
        }
        if out != source { result.push((FAMILY.to_string(), out)); }
        if result.len() >= LIMIT { break; }
    }
    let _ = strip;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use super::wave13a_args::{is_ffi, str_arg};
    match name {
        "masked_range_equalities.variants" => {
            let ffi = is_ffi(a);
            if a.len() < 2 || a.len() > 3 { return Some("ni".into()); }
            let (Some(source), Some(fname)) = (str_arg(a[0], ffi), str_arg(a[1], ffi)) else { return Some("ni".into()) };
            if let Some(h) = a.get(2) { if str_arg(h, ffi).is_none() { return Some("ni".into()); } }
            Some(variants(&source, &fname).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
