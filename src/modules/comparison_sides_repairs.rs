//! comparison_sides_repairs.py: a comparison of two loads written with its sides the other way round.
//! `None` (keep the Python): a non-ASCII numeric character in the source (`\d+` reads Unicode digits in Python).
use super::csource::{blank, find, strip};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, close_paren, group, re, rstrip, slice, slice_from, span, splice, Edit};
use super::cs;
use crate::scan::py_isalnum;

type Text = Vec<char>;

/// `FAMILY`.
pub const FAMILY: &str = "comparison_sides";
const FIELD_TYPE: &str = r"Field_[A-Za-z_]\w*";
const LIMIT: usize = 32;
const SCALAR_CASTS: &str = r"(?:\(\s*(?:[su](?:8|16|32)|f32)\s*\)\s*)*";

fn flip(op: &[char]) -> &'static str {
    match op.iter().collect::<String>().as_str() {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        _ => "!=",
    }
}

fn pointer_cast_full(text: &[char], start: usize, end: usize) -> bool {
    let pat = format!(r"(?:\(\s*{IDENT}(?:\s+{IDENT})*\s*\*+\s*\))\Z");
    re(&pat).match_at(slice(text, start, end), 0).is_some()
}

/// `_operand_end(text, start)`.
fn operand_end(text: &[char], start: usize) -> Option<usize> {
    let rest = slice_from(text, start);
    if let Some(m) = re(r"\s*(M2C_FIELD\s*\(|\*\s*\()").match_at(rest, 0) {
        let paren = start + m[1].unwrap() - 1;
        let end = close_paren(text, paren);
        if let Some(end) = end {
            if end != 0 && text_at_star(rest, &m) && pointer_cast_full(text, paren, end) {
                return cast_operand_end(text, end);
            }
        }
        return end;
    }
    if let Some(m) = re(&format!(r"\s*\(\s*\(\s*{FIELD_TYPE}\s*\*\s*\)")).match_at(rest, 0) {
        let _ = m;
        let first = rest.iter().position(|&c| c == '(').unwrap();
        let stop = close_paren(text, start + first);
        let tail = stop.and_then(|s| re(&format!(r"\s*->\s*{IDENT}")).match_at(slice_from(text, s), 0).map(|t| s + t[1].unwrap()));
        return tail;
    }
    re(&format!(r"\s*{IDENT}(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\]]*\])+")).match_at(rest, 0).map(|m| start + m[1].unwrap())
}

/// `m[1].startswith('*')`: the first group of the opener match begins with `*`.
fn text_at_star(rest: &[char], m: &[Option<usize>]) -> bool {
    rest.get(m[2].unwrap()) == Some(&'*')
}

/// `_cast_operand_end(text, start)`.
fn cast_operand_end(text: &[char], start: usize) -> Option<usize> {
    let rest = slice_from(text, start);
    if let Some(m) = re(r"\s*\(").match_at(rest, 0) {
        let paren = start + m[1].unwrap() - 1;
        let end = close_paren(text, paren);
        if let Some(end) = end {
            if end != 0 && pointer_cast_full(text, paren, end) {
                return cast_operand_end(text, end);
            }
        }
        return end;
    }
    re(&format!(r"\s*(?&)?\s*{IDENT}(?!\s*\()(?:\s*(?:->|\.)\s*{IDENT}|\s*\[[^\]]*\])*")).match_at(rest, 0).map(|m| start + m[1].unwrap())
}

/// `variants(source, name)`; `None` where the Python reads digits its own way.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    if source.iter().any(|c| !c.is_ascii() && c.is_numeric()) { return None; }
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = (sp.0..sp.1.min(clean.len())).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let end = match close(&clean, opening, '{', '}') { Some(e) if e != 0 => e, _ => return Some(vec![]) };
    let mut swaps: Vec<(usize, usize, Text, Vec<Text>)> = vec![];
    let op_re = re(r"(?<![<>=!-])(<=|>=|<|>)(?![<>=])");
    let cand_re = re(&format!(r"M2C_FIELD\s*\(|\*\s*\(|\(\s*\(\s*{FIELD_TYPE}\s*\*\s*\)|{IDENT}"));
    let scalar_end = re(&format!(r"{SCALAR_CASTS}\Z"));
    let scalar_lead = re(&format!(r"\s*{SCALAR_CASTS}"));
    let bare_re = re(&format!(r"{IDENT}(?![\w(])"));
    let after_op = re(r"\s*[-+*/&|^]");
    let before_op = re(r"[-+*/&|^]\s*$");
    let digits = re(r"\d+");
    let window = slice(&clean, opening, end);
    for op in op_re.find_all(window) {
        let at = opening + op[0].unwrap();
        let (op_s, op_e) = span(&op, 1);
        let left_end = rstrip(slice(&clean, 0, at)).len();
        let lo = opening.max(at.saturating_sub(400));
        let mut left_start: Option<usize> = None;
        for cand in cand_re.find_all(slice(&clean, lo, left_end)) {
            let s = lo + cand[0].unwrap();
            let e = operand_end(&clean, s);
            let prev_word = s != 0 && { let c = clean[s - 1]; py_isalnum(c) || c == '_' || c == '.' || c == '>' };
            if e == Some(left_end) && !prev_word {
                left_start = Some(s);
                break;
            }
        }
        let Some(left_start) = left_start else { continue };
        let right_start = opening + op[1].unwrap();
        let ls = scalar_end.search(slice(&clean, opening, left_start), 0).unwrap()[0].unwrap();
        let left_start = opening + ls;
        let cast = scalar_lead.match_at(slice_from(&clean, right_start), 0).unwrap();
        let cast_end = cast[1].unwrap();
        let mut right_end = operand_end(&clean, right_start + cast_end);
        let cast_text = slice(&clean, right_start, right_start + cast_end);
        if right_end.is_none() && !strip(cast_text).is_empty() {
            right_end = bare_re.match_at(&clean, right_start + cast_end).map(|b| b[1].unwrap());
        }
        let Some(right_end) = right_end else { continue };
        if after_op.match_at(slice_from(&clean, right_end), 0).is_some() || before_op.search(slice(&clean, 0, left_start), 0).is_some() { continue; }
        let left = strip(slice(source, left_start, left_end)).to_vec();
        let right = strip(slice(source, right_start, right_end)).to_vec();
        let opt = group(window, &op, 1).to_vec();
        let _ = (op_s, op_e);
        let shape: Vec<Text> = [left.clone(), opt.clone(), right.clone()].iter().map(|p| super::csource::sub(&digits, p, &cs("N"))).collect();
        let mut replacement = right.clone();
        replacement.push(' ');
        replacement.extend(cs(flip(&opt)));
        replacement.push(' ');
        replacement.extend_from_slice(&left);
        swaps.push((left_start, right_end, replacement, shape));
    }
    let mut groups: Vec<(Vec<Text>, Vec<usize>)> = vec![];
    for (i, swap) in swaps.iter().enumerate() {
        match groups.iter_mut().find(|g| g.0 == swap.3) {
            Some(g) => g.1.push(i),
            None => groups.push((swap.3.clone(), vec![i])),
        }
    }
    let limited: Vec<usize> = (0..swaps.len().min(LIMIT)).collect();
    let mut chosen: Vec<Vec<usize>> = groups.iter().filter(|g| g.1.len() > 1).map(|g| g.1.clone()).collect();
    for &i in &limited { chosen.push(vec![i]); }
    if groups.len() > 1 {
        let at = chosen.len() - limited.len();
        chosen.insert(at, (0..swaps.len()).collect());
    }
    let mut result: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    for g in chosen {
        let edits: Vec<Edit> = g.iter().rev().map(|&i| (swaps[i].0, swaps[i].1, swaps[i].2.clone())).collect();
        let text = splice(source.to_vec(), &edits);
        if !seen.contains(&text) {
            seen.push(text.clone());
            result.push((cs(FAMILY), text));
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "comparison_sides_repairs.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)])))),
        _ => None,
    }
}
