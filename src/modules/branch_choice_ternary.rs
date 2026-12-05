//! branch_choice_ternary.py: `if (c) { v = a; } else { v = b; }` written as `v = c ? a : b;`.
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, close_paren, negate, re, slice, slice_from};
use super::cs;
use crate::pyre::Regex;

const FAMILY: &str = "branch_choice_ternary";
const LIMIT: usize = 16;
const IDENT: &str = r"[A-Za-z_]\w*";

type Text = Vec<char>;

fn top_level_comma(text: &[char]) -> bool {
    let mut depth = 0i64;
    for &ch in text {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

struct Site {
    start: usize,
    end: usize,
    v: Text,
    cond: Text,
    a: Text,
    b: Text,
}

fn sites(source: &[char], clean: &[char], opening: usize, end: usize) -> Vec<Site> {
    let if_rx = re(r"\bif\s*\(");
    let then_rx: Regex = re(&format!(r"\s*\{{\s*(?P<v>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+);\s*\}}"));
    let else_rx: Regex = re(&format!(r"\s*else\s*\{{\s*(?P<v>{IDENT})\s*=(?!=)\s*(?P<e>[^;{{}}]+);\s*\}}"));
    let chain = re(r"\s*else\b");
    let mut out = vec![];
    for hit in super::pattern_repairs::finditer(&if_rx, clean, opening, end) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let cond_open = he - 1;
        let Some(cond_close) = close_paren(clean, cond_open) else { continue };
        if cond_close > end {
            continue;
        }
        let Some(then) = then_rx.match_at(clean, cond_close) else { continue };
        let (tv, te) = (then_rx.names["v"], then_rx.names["e"]);
        let then_end = then[1].unwrap();
        let Some(other) = else_rx.match_at(clean, then_end) else { continue };
        let (ov, oe) = (else_rx.names["v"], else_rx.names["e"]);
        let g = |t: &[char], m: &[Option<usize>], k: usize| t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].to_vec();
        if g(clean, &other, ov) != g(clean, &then, tv) || chain.match_at(clean, other[1].unwrap()).is_some() {
            continue;
        }
        let a = strip(&g(source, &then, te)).to_vec();
        let b = strip(&g(source, &other, oe)).to_vec();
        let cond = strip(slice(source, cond_open + 1, cond_close - 1)).to_vec();
        if a.is_empty() || b.is_empty() || cond.is_empty() || top_level_comma(&a) || top_level_comma(&b) {
            continue;
        }
        out.push(Site { start: hs, end: other[1].unwrap(), v: g(clean, &then, tv), cond, a, b });
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut ordered = edits.to_vec();
    ordered.sort();
    let mut source = source.to_vec();
    for (start, stop, text) in ordered.iter().rev() {
        let mut next = slice(&source, 0, *start).to_vec();
        next.extend_from_slice(text);
        next.extend_from_slice(slice_from(&source, *stop));
        source = next;
    }
    source
}

fn render(v: &[char], c: &[char], a: &[char], b: &[char]) -> Text {
    let mut t = v.to_vec();
    t.extend(cs(" = ("));
    t.extend_from_slice(c);
    t.extend(cs(") ? "));
    t.extend_from_slice(a);
    t.extend(cs(" : "));
    t.extend_from_slice(b);
    t.push(';');
    t
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    let found = sites(source, &clean, opening, end);
    if found.is_empty() {
        return vec![];
    }
    let plain: Vec<(usize, usize, Text)> = found.iter().map(|s| (s.start, s.end, render(&s.v, &s.cond, &s.a, &s.b))).collect();
    let mut out: Vec<Text> = vec![apply(source, &plain)];
    if found.len() > 1 {
        for e in &plain {
            out.push(apply(source, std::slice::from_ref(e)));
        }
    }
    for s in &found {
        if let Some(inverse) = negate(&s.cond) {
            if !inverse.is_empty() {
                out.push(apply(source, &[(s.start, s.end, render(&s.v, &inverse, &s.b, &s.a))]));
            }
        }
    }
    let mut unique: Vec<Text> = vec![];
    for child in out {
        if child != source && !unique.contains(&child) {
            unique.push(child);
        }
    }
    unique.into_iter().take(LIMIT).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "branch_choice_ternary.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
