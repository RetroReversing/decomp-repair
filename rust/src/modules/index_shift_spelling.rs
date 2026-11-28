//! index_shift_spelling.py: `index * 4` in an address spelled `index << 2` (and back).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, span, Edit};
use super::cs;

const FAMILY: &str = "index_shift_spelling";
const LIMIT: usize = 24;

fn shift_of(k: u32) -> u32 {
    match k { 2 => 1, 4 => 2, 8 => 3, _ => 4 }
}

fn text_int(t: &[char]) -> u32 {
    t.iter().collect::<String>().parse().unwrap()
}

/// `_group_products`: `(at, end of k)` for `+ (EXPR) * k)`, `+ ((EXPR) * k))` and `[(EXPR) * k]`, with `k` too.
fn group_products(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, u32)> {
    let rx = re(r"\)\s*\*\s*(?P<k>2|4|8|16)(?P<post>\s*[\])])");
    let g_k = rx.names["k"];
    let in_plus_bracket = |c: Option<char>| match c { None => true, Some(c) => c == '+' || c == '[' };
    let mut found = vec![];
    for hit in finditer(&rx, clean, start, end) {
        let (hs, _) = span(&hit, 0);
        let (mut depth, mut at) = (0i32, hs);
        while at > start {
            depth += (clean[at] == ')') as i32 - (clean[at] == '(') as i32;
            if depth == 0 {
                break;
            }
            at -= 1;
        }
        if depth != 0 || at <= start {
            continue;
        }
        let before = super::pattern_repairs::rstrip(slice(clean, 0, at));
        let ends_paren = before.last() == Some(&'(');
        if ends_paren && in_plus_bracket(super::pattern_repairs::rstrip(&before[..before.len() - 1]).last().copied()) {
        } else if !in_plus_bracket(before.last().copied()) {
            continue;
        }
        let (ks, ke) = span(&hit, g_k);
        found.push((at, ke, text_int(&clean[ks..ke])));
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let (lo, hi) = (part.opening + 1, part.end);
    let mut spans: Vec<Edit> = vec![];
    let product = re(&format!(r"(?P<pre>[+\[]\s*\(?\s*)(?P<x>{IDENT})\s*\*\s*(?P<k>2|4|8|16)(?P<post>\s*[\])])"));
    let (p_x, p_k) = (product.names["x"], product.names["k"]);
    for hit in finditer(&product, clean, lo, hi) {
        let x: String = group(clean, &hit, p_x).iter().collect();
        let k = text_int(group(clean, &hit, p_k));
        spans.push((span(&hit, p_x).0, span(&hit, p_k).1, cs(&format!("({x} << {})", shift_of(k)))));
    }
    for (at, stop, k) in group_products(clean, lo, hi) {
        let close_at = (at..stop).rev().find(|&i| clean[i] == ')').map_or(0, |i| i + 1);
        let mut operand: Vec<char> = slice(source, at, close_at).to_vec();
        let mut t = cs("(");
        t.append(&mut operand);
        t.extend(cs(&format!(" << {})", shift_of(k))));
        spans.push((at, stop, t));
    }
    let shift = re(&format!(r"(?P<pre>[+\[]\s*)\(?\s*(?P<x>{IDENT})\s*<<\s*(?P<k>[1-4])\s*\)?(?P<post>\s*[\])])"));
    let (s_pre, s_x, s_k, s_post) = (shift.names["pre"], shift.names["x"], shift.names["k"], shift.names["post"]);
    for hit in finditer(&shift, clean, lo, hi) {
        let (xs, _) = span(&hit, s_x);
        let ke = span(&hit, s_k).1;
        let rest = super::pattern_repairs::lstrip(slice(clean, ke, clean.len()));
        let paren_inside = slice(clean, span(&hit, s_pre).0, xs).contains(&'(');
        let mut end = ke;
        if rest.first() == Some(&')') && paren_inside {
            end += 1;
        }
        let x: String = group(clean, &hit, s_x).iter().collect();
        let k = text_int(group(clean, &hit, s_k));
        let begin = xs - (clean[xs - 1] == '(') as usize;
        let stop = if end <= span(&hit, s_post).1 { end } else { ke };
        spans.push((begin, stop, cs(&format!("{x} * {}", 1u32 << k))));
    }
    spans.sort();
    let mut result: Vec<Vec<char>> = vec![];
    let mut push = |t: Vec<char>| if !result.contains(&t) { result.push(t) };
    for one in &spans {
        push(edit(source, &[one.clone()]));
    }
    if spans.len() > 1 {
        push(edit(source, &spans));
    }
    result.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "index_shift_spelling.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
