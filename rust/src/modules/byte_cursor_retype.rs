//! byte_cursor_retype.py: m2c's typed pointer local over byte tables, whose offsets are bytes, declared `char *`.
//! `None` (`ni`): a scale literal Python's `int(x, 0)` rejects (leading zero decimal) or beyond 128 bits.
use super::csource::{blank, find};
use super::pattern_repairs::{finditer, lstrip, re, rstrip, slice};
use super::wave3_m_util::{grp, int0, span};
use super::cs;
use std::collections::BTreeSet;

type Text = Vec<char>;
const FAMILY: &str = "byte_cursor_retype";

fn ends(t: &[char], any: &[&str]) -> bool {
    any.iter().any(|p| {
        let p = cs(p);
        t.len() >= p.len() && t[t.len() - p.len()..] == p[..]
    })
}

fn byte_use(body: &[char], hs: usize, he: usize, size: u128) -> Result<bool, ()> {
    let before = rstrip(&body[..hs]);
    if lstrip(&body[he..]).first() != Some(&')') || before.last() != Some(&'+') {
        return Ok(false);
    }
    let offset = rstrip(&before[..before.len() - 1]);
    if offset.last() != Some(&')') {
        return Ok(false);
    }
    let last_semi = offset.iter().rposition(|&c| c == ';');
    let last_brace = offset.iter().rposition(|&c| c == '{');
    let start = match (last_semi, last_brace) {
        (Some(a), Some(b)) => a.max(b) + 1,
        (Some(a), None) => a + 1,
        (None, Some(b)) => b + 1,
        (None, None) => 0,
    };
    let scale_re = re(r"\*\s*(0x[0-9A-Fa-f]+|\d+)\)");
    let hits = scale_re.find_all(&offset[start..]);
    let Some(last) = hits.last() else { return Ok(false) };
    let val = int0(grp(&offset[start..], last, 1).unwrap())?.ok_or(())?;
    Ok(val % size == 0)
}

pub fn retyped(clean: &[char], lo: usize, hi: usize) -> Result<Vec<(usize, usize, Text)>, ()> {
    let arr_re = re(r"\bextern\s+(?:char|s8|u8)\s+([A-Za-z_]\w*)\s*\[\s*\]\s*;");
    let arrays: BTreeSet<Text> = arr_re.find_all(clean).iter().map(|m| grp(clean, m, 1).unwrap().to_vec()).collect();
    let decl_re = re(r"(?<=[;{}\n])([ \t]*)(s16|u16|s32|u32|f32) \*([A-Za-z_]\w*);");
    let assign_re = re(r"\s*=(?!=)\s*([^;]*);");
    let mut out = vec![];
    for d in finditer(&decl_re, clean, lo, hi) {
        let ty: String = grp(clean, &d, 2).unwrap().iter().collect();
        let size: u128 = match ty.as_str() { "s16" | "u16" => 2, _ => 4 };
        let name = grp(clean, &d, 3).unwrap();
        let name_s: String = name.iter().collect();
        let de = d[1].unwrap();
        let body = slice(clean, de, hi);
        let mut values: Vec<Text> = vec![];
        let (mut offsets, mut other) = (0usize, 0usize);
        let word_re = re(&format!(r"(?<![\w.>])\b{name_s}\b"));
        for hit in word_re.find_all(body) {
            let (hs, he) = span(&hit, 0);
            let assigned = assign_re.match_at(&body[he..], 0);
            if let Some(am) = assigned {
                if ends(rstrip(&body[..hs]), &[";", "{", "}", ":", ")"]) {
                    values.push(rstrip(lstrip(grp(&body[he..], &am, 1).unwrap())).to_vec());
                    continue;
                }
            }
            if byte_use(body, hs, he, size)? {
                offsets += 1;
            } else {
                other += 1;
            }
        }
        if !values.is_empty() && offsets > 0 && other == 0 && values.iter().all(|v| arrays.contains(v)) {
            out.push((span(&d, 2).0, de, cs(&format!("char *{name_s};"))));
        }
    }
    Ok(out)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((lo, hi)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = clean[lo..hi.min(clean.len())].iter().position(|&c| c == '{').map(|p| p + lo) else {
        return Some(vec![]);
    };
    let edits = retyped(&clean, opening, hi).ok()?;
    if edits.is_empty() {
        return Some(vec![]);
    }
    let mut s = source.to_vec();
    for (a, b, rep) in edits.into_iter().rev() {
        let mut n = s[..a].to_vec();
        n.extend(rep);
        n.extend_from_slice(&s[b..]);
        s = n;
    }
    Some(vec![(cs(FAMILY), s)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_cursor_retype.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
