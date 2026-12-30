//! masked_compare_signed_cast.py: a masked field compared with a small constant, wrapped in an `(s16)` cast so the compare is signed.
use super::integer_repair_support::view;
use super::default_alias_label_reset::int0;
use super::pattern_repairs::{finditer, re, slice, span};

type Text = Vec<char>;

const FAMILY: &str = "masked_compare_signed_cast";
const LIMIT: usize = 4;

fn chars(s: &str) -> Text {
    s.chars().collect()
}

/// `_python_open_of(clean, close)`: the `(` that balances the `)` at (or before) `close`.
fn open_of(clean: &[char], close: usize) -> Option<usize> {
    let mut depth: i64 = 0;
    for index in (0..=close.min(clean.len().saturating_sub(1))).rev() {
        depth += (clean[index] == ')') as i64 - (clean[index] == '(') as i64;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

/// `variants(source, name)`; `None` when Python raises (a mask with leading zeros read by `int(x, 0)`, or no `)` within 40
/// characters after the mask): keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let site = re(r"&\s*(?P<mask>0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*(?P<op><=|>=|<|>)(?![<>=])\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uU]?\b");
    let cast = re(r"\(\s*(?:s8|s16|s32|u32|int)\s*\)\s*$");
    let clean = &part.clean;
    let mut sites: Vec<(usize, usize)> = vec![];
    for hit in finditer(&site, clean, part.opening, part.end) {
        let (ms, me) = span(&hit, 1);
        // past 15 bits the cast would turn a large masked value negative
        if int0(&clean[ms..me])? > 0x7FFF {
            continue;
        }
        let window = slice(clean, me, me + 40);
        let close = me + window.iter().position(|&c| c == ')')?;
        let Some(start) = open_of(clean, close) else { continue };
        if cast.search(&clean[..start], 0).is_some() {
            continue;
        }
        sites.push((start, close + 1));
    }
    let ins = chars("(s16) ");
    let mut out: Vec<Text> = vec![];
    for &(start, _) in &sites {
        let mut t = source[..start].to_vec();
        t.extend_from_slice(&ins);
        t.extend_from_slice(&source[start..]);
        out.push(t);
    }
    if sites.len() > 1 {
        let mut text = source.to_vec();
        for &(start, _) in sites.iter().rev() {
            let mut t = text[..start].to_vec();
            t.extend_from_slice(&ins);
            t.extend_from_slice(&text[start..]);
            text = t;
        }
        out.push(text);
    }
    let mut uniq: Vec<Text> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq.into_iter().map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "masked_compare_signed_cast.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&chars(f)), s(t)]))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::cs;

    #[test]
    fn a_full_halfword_mask_is_not_cast_signed() {
        let made = |mask: &str| variants(&cs(&format!("void f(s32 a) {{\n    if ((a & {mask}) >= 0x18) {{\n        g();\n    }}\n}}\n")), &cs("f")).unwrap().len();
        assert_eq!((made("0xFF"), made("0xFFFF")), (1, 0));
    }
}
