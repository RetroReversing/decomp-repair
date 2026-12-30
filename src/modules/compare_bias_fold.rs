//! compare_bias_fold.py: `(x + 1) <= K` written as `x < K`. `variants` is the module's only public function.
use super::integer_repair_support::view;
use super::pattern_repairs::{finditer, group, py_int, re, rstrip, slice, span, splice, Edit};
use super::cs;

const FAMILY: &str = "compare_bias_fold";
const LIMIT: usize = 4;
const NUM: &str = r"0[xX][0-9A-Fa-f]+|\d+";

/// `_open_of(clean, close)` (the Python loop and the `_scan.open_every` kernel answer the same).
fn open_of(clean: &[char], close: usize) -> Option<usize> {
    let mut depth = 0i64;
    for index in (0..=close).rev() {
        depth += (clean[index] == ')') as i64 - (clean[index] == '(') as i64;
        if depth == 0 {
            return Some(index);
        }
    }
    None
}

/// `int(text, 0)` for a literal the SITE pattern matched: `None` when Python raises (`010`) or it is huge.
fn int0(text: &[char]) -> Option<i128> {
    if text.len() > 1 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X') {
        return py_int(text, 16);
    }
    py_int(text, 10).and_then(|v| if text.len() > 1 && text[0] == '0' && v != 0 { None } else { Some(v) })
}

fn number(value: i128, like: &[char]) -> Vec<char> {
    if like.len() >= 2 && like[0] == '0' && (like[1] == 'x' || like[1] == 'X') {
        cs(&format!("0x{value:X}"))
    } else {
        cs(&value.to_string())
    }
}

fn first_paren(clean: &[char], from: usize) -> usize {
    from + clean[from..].iter().position(|&c| c == ')').unwrap()
}

/// `variants(source, name)`. `None`: a literal Python's `int(text, 0)` rejects (`010`) or too large: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let site = re(&format!(r"\+\s*(?P<c>{NUM})\s*\)\s*(?P<op><=|>=|<|>)(?![<>=])\s*(?P<k>{NUM})(?P<u>[uU]?)\b"));
    let bounded = re(r"\+\s*1\s*\)\s*<=\s*\(");
    let bad = re(r"[?:]|(?<![<>=!])=(?!=)|&&|\|\|");
    let (gc, gop, gk, gu) = (site.names["c"], site.names["op"], site.names["k"], site.names["u"]);
    let mut edits: Vec<Edit> = vec![];
    for hit in finditer(&site, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let c = int0(group(clean, &hit, gc))?;
        let k = int0(group(clean, &hit, gk))?;
        let close = first_paren(clean, hs);
        let Some(start) = open_of(clean, close) else { continue };
        if !(0 < c && c < k) {
            continue;
        }
        // `*(s16 *)(p + 0x20) >= K`: the constant there is part of an address, not of the value compared
        let before = rstrip(slice(clean, 0, start));
        let cast = before.last() == Some(&')') && rstrip(&before[..before.len() - 1]).last() == Some(&'*');
        if cast || before.last() == Some(&'*') {
            continue;
        }
        let inner = rstrip(slice(source, start + 1, hs));
        if inner.is_empty() || bad.search(slice(clean, start + 1, hs), 0).is_some() {
            continue;
        }
        let mut bound = k - c;
        let mut op: Vec<char> = group(clean, &hit, gop).to_vec();
        if op == cs("<=") && c == 1 {
            op = cs("<");
            bound = k;
        }
        let mut text = inner.to_vec();
        text.push(' ');
        text.extend(op);
        text.push(' ');
        text.extend(number(bound, group(clean, &hit, gk)));
        text.extend_from_slice(group(clean, &hit, gu));
        edits.push((start, he, text));
    }
    for hit in finditer(&bounded, clean, part.opening, part.end) {
        let (hs, he) = span(&hit, 0);
        let close = first_paren(clean, hs);
        let Some(start) = open_of(clean, close) else { continue };
        let mut depth = 0i64;
        let mut end = None;
        for index in (he - 1)..part.end {
            depth += (clean[index] == '(') as i64 - (clean[index] == ')') as i64;
            if depth == 0 {
                end = Some(index + 1);
                break;
            }
        }
        let inner = rstrip(slice(source, start + 1, hs));
        let Some(end) = end else { continue };
        if inner.is_empty() || bad.search(slice(clean, start + 1, hs), 0).is_some() {
            continue;
        }
        let mut text = inner.to_vec();
        text.extend(cs(" < "));
        text.extend_from_slice(slice(source, he - 1, end));
        edits.push((start, end, text));
    }
    edits.sort();
    let mut out: Vec<Vec<char>> = edits.iter().map(|e| splice(source.to_vec(), std::slice::from_ref(e))).collect();
    if edits.len() > 1 {
        let rev: Vec<Edit> = edits.iter().rev().cloned().collect();
        out.push(splice(source.to_vec(), &rev));
    }
    let mut uniq: Vec<Vec<char>> = vec![];
    for t in out {
        if !uniq.contains(&t) {
            uniq.push(t);
        }
    }
    uniq.truncate(LIMIT);
    Some(uniq.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "compare_bias_fold.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
        }),
        _ => None,
    }
}
