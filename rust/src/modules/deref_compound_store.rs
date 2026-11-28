//! deref_compound_store.py: `*p = *p + k;` (a place behind a pointer assigned its own value and an operand) as `*p += k;`.
//! Complete for every argument.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice_from};
use super::wave3_m_util::{fullmatch, grp, span, sub};
use super::cs;
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;

const FAMILY: &str = "deref_compound_store";
const LIMIT: usize = 8;
const CAST: &str = r"\(\s*(?:s32|u32|int|long|unsigned|signed|unsigned int|signed int|unsigned long)\s*\)\s*";
const CALL: &str = r"(?<![\w.])(?!sizeof\b|M2C_(?:FIELD|BITWISE)\b)[A-Za-z_]\w*\s*\(|\+\+|--";
const TERM: &str = r"(?:-?(?:0[xX][0-9A-Fa-f]+|\d+(?:\.\d+f?)?)[uUlL]*|[A-Za-z_]\w*(?:(?:->|\.)\w+)*)";

fn whole_group(t: &[char]) -> bool { t.first() == Some(&'(') && close_paren(t, 0) == Some(t.len()) }

/// `_bare(text)`: without whole-expression parentheses and 32-bit integer casts in front of it.
fn bare(text: &[char]) -> Text {
    let cast = re(CAST);
    let mut text = strip(text).to_vec();
    loop {
        if let Some(c) = cast.match_at(&text, 0) {
            text = strip(slice_from(&text, c[1].unwrap())).to_vec();
        } else if text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
            text = strip(&text[1..text.len() - 1]).to_vec();
        } else {
            return text;
        }
    }
}

fn squeeze(text: &[char]) -> Text { sub(&re(r"\s+"), &[], text, 0) }

/// `_operand(tail)`.
fn operand(tail: Option<(Text, Text)>) -> Option<(Text, Text)> {
    let (op, k) = tail?;
    let k = strip(&k).to_vec();
    let term = cs(TERM);
    if fullmatch(&[&term], 0, &k).is_some() || whole_group(&k) { Some((op, k)) } else { None }
}

/// `_TAIL.match(text)`: `(op, k)`.
fn tail_match(tail_re: &Regex, text: &[char]) -> Option<(Text, Text)> {
    let m = tail_re.match_at(text, 0)?;
    Some((grp(text, &m, 1).unwrap().to_vec(), grp(text, &m, 2).unwrap().to_vec()))
}

/// `_update(lhs, rhs)`: `(operator, operand)` when `rhs` is `lhs op operand`.
fn update(lhs: &[char], rhs: &[char], tail_re: &Regex) -> Option<(Text, Text)> {
    let place = squeeze(&bare(lhs));
    let mut value = bare(rhs);
    if let Some(c) = re(CAST).match_at(&value, 0) { value = slice_from(&value, c[1].unwrap()).to_vec(); }
    if value.first() == Some(&'(') {
        if let Some(end) = close_paren(&value, 0) {
            if squeeze(&bare(&value[..end])) == place {
                let rest = strip(slice_from(&value, end)).to_vec();
                return operand(tail_match(tail_re, &rest));
            }
        }
    }
    let squeezed = squeeze(&value);
    if squeezed.starts_with(&place) {
        return operand(tail_match(tail_re, &squeezed[place.len()..]));
    }
    None
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = clean[..hi.min(clean.len())].iter().enumerate().skip(lo).find(|(_, &c)| c == '{').map(|(i, _)| i) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let tail_re = crate::modules::rx(&[&cs(r"([-+|&^])(.+)\Z")], DOTALL);
    let store = re_m(r"(?<=[;{}\n])([ \t]*)((?:\*|\(|[A-Za-z_])[^;={}\n]*?)\s*=(?!=)\s*([^;={}\n]+);");
    let (call, ptr, decl) = (re(CALL), re(r"\*|->|\["), re(r"(?:const|volatile|static|register|struct|union)\b"));
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    for hit in finditer(&store, &clean, opening, end) {
        let (ls, le) = span(&hit, 2);
        let (rs, re_) = span(&hit, 3);
        let lhs = strip(&source[ls..le]).to_vec();
        let rhs = strip(&source[rs..re_]).to_vec();
        if ptr.search(&lhs, 0).is_none() || call.search(&lhs, 0).is_some() || call.search(&rhs, 0).is_some() { continue; }
        if decl.match_at(&lhs, 0).is_some() { continue; }
        if let Some((op, k)) = update(&lhs, &rhs, &tail_re) {
            let mut t = lhs.clone();
            t.push(' ');
            t.extend(op);
            t.extend(cs("= "));
            t.extend(k);
            t.push(';');
            edits.push((ls, hit[1].unwrap(), t));
        }
    }
    if edits.is_empty() { return vec![]; }
    let apply = |chosen: &[(usize, usize, Text)]| -> Text {
        let mut text = source.to_vec();
        let mut sorted = chosen.to_vec();
        sorted.sort();
        for (s, e, new) in sorted.into_iter().rev() {
            let mut t = text[..s.min(text.len())].to_vec();
            t.extend(new);
            t.extend_from_slice(slice_from(&text, e));
            text = t;
        }
        text
    };
    let mut result: Vec<Text> = vec![];
    if edits.len() > 1 { result.push(apply(&edits)); }
    for e in &edits { result.push(apply(std::slice::from_ref(e))); }
    let mut uniq: Vec<Text> = vec![];
    for t in result { if !uniq.contains(&t) { uniq.push(t); } }
    uniq.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "deref_compound_store.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
