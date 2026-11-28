//! signed_shift_operand.py: a right shift of an unsigned expression, written as the arithmetic shift the target's `sra` shows.
//! Complete for every argument.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, rstrip, slice, Edit};
use super::wave3_m_util::grp;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "signed_shift_operand";
const LIMIT: usize = 6;
const ID: &str = r"[A-Za-z_]\w*";
const UNSIGNED: &str = r"(?:u32|unsigned(?:\s+(?:int|long))?)";

/// `_open_of(clean, end)`: the `(` that matches the `)` at `end`.
fn open_of(clean: &[char], end: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in (0..=end).rev() {
        depth += (clean[index] == ')') as i64;
        depth -= (clean[index] == '(') as i64;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

fn collapse(t: &[char]) -> Text {
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

/// `variants(source, name, header='', asm='')`.
pub fn variants(source: &[char], name: &[char], _header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    if !asm.is_empty() && re(r"\bsra\b").search(asm, 0).is_none() {
        return vec![];
    }
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let decl = re(&format!(r"(?<![\w])(?:register\s+)?{UNSIGNED}\s+(?P<n>{ID})\s*[;,)=]"));
    let region = slice(clean, 0, part.end);
    let mut unsigned: Vec<Text> = vec![];
    for h in decl.find_all(region) {
        let n = grp(region, &h, 1).unwrap().to_vec();
        if !unsigned.contains(&n) {
            unsigned.push(n);
        }
    }
    if unsigned.is_empty() {
        return vec![];
    }
    let shift = re(r">>\s*(?:0[xX][0-9a-fA-F]+|\d+)\b");
    let id_end = re(&format!(r"{ID}$"));
    let id_at_end = re(&format!(r"({ID})$"));
    let call_kw = re(r"\b(?:return|if|while)$");
    let close_end = re(r"\)\s*$");
    let cast4 = re(r"\(\s*(?:s32|int|long|s16|s8)\s*\)\s*$");
    let cast3 = re(r"\(\s*(?:s32|int|long)\s*\)\s*$");
    let member = re(r"(?:\.|->)$");
    let ids = re(ID);
    let mut sites: Vec<(usize, Text)> = vec![];
    for hit in finditer(&shift, clean, part.opening, part.end) {
        let left = rstrip(slice(clean, 0, hit[0].unwrap()));
        let (operand, at): (Text, usize);
        if left.last() == Some(&')') {
            let Some(opening) = open_of(left, left.len() - 1) else { continue };
            let before = rstrip(&left[..opening]);
            if id_end.search(before, 0).is_some() && call_kw.search(before, 0).is_none() {
                continue;
            }
            if close_end.search(before, 0).is_some() && cast4.search(before, 0).is_some() {
                continue;
            }
            operand = left[opening..].to_vec();
            at = opening;
        } else {
            let Some(token) = id_at_end.search(left, 0) else { continue };
            let ts = token[2].unwrap();
            if member.search(rstrip(&left[..ts]), 0).is_some() || cast3.search(&left[..ts], 0).is_some() {
                continue;
            }
            operand = left[ts..token[3].unwrap()].to_vec();
            at = ts;
        }
        let touches = ids.find_all(&operand).iter().any(|m| unsigned.contains(&operand[m[0].unwrap()..m[1].unwrap()].to_vec()));
        if !touches {
            continue;
        }
        sites.push((at, collapse(&operand)));
    }
    if sites.is_empty() {
        return vec![];
    }
    let mut by_text: Vec<(Text, Vec<usize>)> = vec![];
    for (at, text) in sites {
        match by_text.iter_mut().find(|(k, _)| *k == text) {
            Some((_, v)) => v.push(at),
            None => by_text.push((text, vec![at])),
        }
    }
    let texts: Vec<usize> = (0..by_text.len().min(LIMIT)).collect();
    let mut groups: Vec<Vec<usize>> = vec![];
    if texts.len() > 1 {
        groups.push(texts.clone());
    }
    groups.extend(texts.iter().map(|&t| vec![t]));
    let mut out: Vec<(Text, Text)> = vec![];
    for g in groups {
        let edits: Vec<Edit> = g.iter().flat_map(|&t| by_text[t].1.iter().map(|&at| (at, at, cs("(s32) ")))).collect();
        let item = (cs(FAMILY), edit(source, &edits));
        if !out.contains(&item) {
            out.push(item);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "signed_shift_operand.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
