//! shared_shift_zero_use.py: a shift used twice in a sum, with a `v & mask` use added. Complete for every argument
//! (the Python never raises).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice};
use super::wave3_m_util::sub;
use super::cs;
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;
const LIMIT: usize = 8;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] { rstrip(lstrip(t)) }
fn cl(clean: &[char], at: usize) -> Option<usize> { close(clean, at, '(', ')') }

/// `_bits(rhs)`.
fn bits(rhs: &[char]) -> u32 {
    let pat = super::rx(&[&cs(r"^(.+?)\s*(?:\*\s*(\d+)|<<\s*(\d+))\s*$")], DOTALL);
    let Some(m) = pat.match_at(rhs, 0) else { return 0 };
    let num = |k: usize| g(&rhs[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]).parse::<u128>().ok();
    if m[4].is_some() {
        match num(2) {
            Some(n) if n & n.wrapping_sub(1) == 0 && (2..=256).contains(&n) => n.trailing_zeros(),
            _ => 0,
        }
    } else {
        match num(3) { Some(n) if (1..=8).contains(&n) => n as u32, _ => 0 }
    }
}

fn impure() -> Regex { re(r"\+\+|--|(?<![=!<>])=(?!=)|\b[A-Za-z_]\w*\s*\(|\bvolatile\b") }

/// `_pure(text)`.
fn pure(text: &[char]) -> bool {
    let cleaned = sub(&re(r"\(\s*[A-Za-z_][\w ]*\*+\s*\)"), &[], text, 0);
    impure().search(&cleaned, 0).is_none()
}

fn cast_re() -> Regex { re(r"\(\s*(?:u32|s32|int|unsigned|unsigned int)\s*\)\s*$") }

struct Shape { start: usize, end: usize, left: Text, assign: Text, right: Text, var: Text, mask: u128 }

fn shapes(part: &super::integer_repair_support::View) -> Vec<Shape> {
    let clean = &part.clean;
    let mut found = vec![];
    let region = slice(clean, part.opening + 1, part.end);
    let ws_close = re(r"\s*\)");
    for hit in finditer(&re(&format!(r"\(\s*({IDENT})\s*=\s*(?!=)")), region, 0, region.len()) {
        let a_open = part.opening + 1 + hit[0].unwrap();
        let Some(a_close) = cl(clean, a_open) else { continue };
        let var = group(region, &hit, 1).to_vec();
        let rhs = strip(slice(clean, part.opening + 1 + hit[1].unwrap(), a_close - 1));
        let b = bits(rhs);
        if b == 0 || !pure(rhs) { continue; }
        let before = rstrip(&clean[..a_open]);
        if before.last() != Some(&'+') { continue; }
        let Some(tail) = ws_close.match_at(slice(clean, a_close, clean.len()), 0) else { continue };
        let mut g1_close = a_close + tail[1].unwrap();
        let mut g1_open = None;
        let mut depth = 0i64;
        let mut i = a_open;
        while i > part.opening + 1 {
            i -= 1;
            match clean[i] {
                ')' => depth += 1,
                '(' => { if depth == 0 { g1_open = Some(i); break; } depth -= 1; }
                _ => {}
            }
        }
        let Some(mut g1_open) = g1_open else { continue };
        if cl(clean, g1_open) != Some(g1_close) { continue; }
        let plus = before.iter().rposition(|&c| c == '+').unwrap();
        let left = strip(slice(clean, g1_open + 1, plus)).to_vec();
        let wrap = cast_re().search(&clean[..g1_open], 0);
        let outer = match &wrap { Some(w) => rstrip(&clean[..w[0].unwrap()]).to_vec(), None => vec![] };
        let closing = ws_close.match_at(slice(clean, g1_close, clean.len()), 0);
        if let (Some(_), Some(c)) = (&wrap, &closing) {
            if outer.last() == Some(&'(') && cl(clean, outer.len() - 1) == Some(g1_close + c[1].unwrap()) {
                g1_open = outer.len() - 1;
                g1_close += c[1].unwrap();
            }
        }
        let Some(second) = re(r"\s*\+\s*\(").match_at(slice(clean, g1_close, clean.len()), 0) else { continue };
        let g2_open = g1_close + second[1].unwrap() - 1;
        let Some(g2_close) = cl(clean, g2_open) else { continue };
        let inner = strip(slice(clean, g2_open + 1, g2_close - 1)).to_vec();
        let v = g(&var);
        let Some(end_hit) = re(&format!(r"\+\s*{v}$")).search(&inner, 0) else { continue };
        let right = strip(&inner[..end_hit[0].unwrap()]).to_vec();
        if left.is_empty() || right.is_empty() || !pure(&left) || !pure(&right) { continue; }
        let both: Text = [&left[..], &cs(" ")[..], &right[..]].concat();
        if re(&format!(r"\b{v}\b")).search(&both, 0).is_some() { continue; }
        let mut start = g1_open;
        if let Some(c) = cast_re().search(&clean[..g1_open], 0) { start = c[0].unwrap(); }
        if re(&format!(r"\b{v}\b")).find_all(slice(clean, start, g2_close)).len() != 2 { continue; }
        found.push(Shape { start, end: g2_close, left, assign: clean[a_open..a_close].to_vec(), right, var, mask: (1u128 << b) - 1 });
    }
    found
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let mut result: Vec<(&str, Text)> = vec![];
    for s in shapes(&part) {
        let (l, a, r, v) = (g(&s.left), g(&s.assign), g(&s.right), g(&s.var));
        let chain = format!("{l} + {a} + {v} + {r}");
        result.push(("shared_shift_chain", edit(source, &[(s.start, s.end, cs(&chain))])));
        result.push(("shared_shift_zero_use", edit(source, &[(s.end, s.end, cs(&format!(" + ({v} & {})", s.mask)))])));
        result.push(("shared_shift_combination", edit(source, &[(s.start, s.end, cs(&format!("{chain} + ({v} & {})", s.mask)))])));
    }
    let mut out: Vec<(Text, Text)> = vec![];
    for (family, text) in result {
        if text != source && !out.iter().any(|o| o.1 == text) { out.push((cs(family), text)); }
    }
    out.truncate(LIMIT);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "shared_shift_zero_use.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
