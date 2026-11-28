//! float_clamp_reads.py: two float spellings m2c gives a clamp of fields (min_clamp_field_reads, product_store_retarget).
//!
//! Domain: `_products` answers `ni` when Python would raise (no `product_N` name free among 100, or the local's declaration
//! not found again in the child).
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;

const FAMILY_MIN: &str = "min_clamp_field_reads";
const FAMILY_PRODUCT: &str = "product_store_retarget";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const READ: &str = r"(?:\(\s*\(\s*\w+\s*\*\s*\)\s*\(\s*\(\s*\(\s*char\s*\*\s*\)\s*\w+\s*\)\s*\+\s*0[xX][0-9a-fA-F]+\s*\)\s*\)\s*->\s*\w+|\w+\s*->\s*\w+|[A-Z]\w*)";

type Cand = (Vec<char>, Vec<char>);

fn span_of(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let sp = find(source, name)?;
    let clean = blank(source);
    let head = rx(&[&cs(r"\b"), &escape(name), &cs(r"\s*\([^{};]*\)\s*\{")], 0).search(&clean[sp.0..sp.1], 0)?;
    Some((sp.0 + head[1].unwrap() - 1, sp.1))
}

fn mention(name: &[char]) -> crate::pyre::Regex {
    rx(&[&cs(r"(?<![\w.>])"), &escape(name), &cs(r"\b")], 0)
}

fn floats(body: &[char]) -> Vec<Vec<char>> {
    let re = rx(&[&cs(&format!(r"^[ \t]*(?:f32|float)[ \t]+({IDENT})[ \t]*;"))], MULTILINE);
    let mut out: Vec<Vec<char>> = vec![];
    for c in re.find_all(body) {
        let g = grp(body, &c, 1).unwrap().to_vec();
        if !out.contains(&g) { out.push(g); }
    }
    out
}

/// `_close(text, at)`: the first `}` that closes a block opened before `at`.
fn close_at(text: &[char], at: usize) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        if text[i] == '{' { depth += 1; } else if text[i] == '}' {
            depth -= 1;
            if depth < 0 { return Some(i); }
        }
    }
    None
}

fn decl_re(v: &[char], capture_indent: bool) -> crate::pyre::Regex {
    let pre = if capture_indent { r"^([ \t]*)" } else { r"^[ \t]*" };
    rx(&[&cs(pre), &cs(r"(?:f32|float)[ \t]+"), &escape(v), &cs(r"[ \t]*;[ \t]*\n")], MULTILINE)
}

fn min_clamps(source: &[char], span: (usize, usize)) -> Vec<Cand> {
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let fl = floats(body);
    let shape = rx(&[&cs(&format!(
        r"^(?P<i>[ \t]*)(?P<t>{IDENT})\s*=\s*(?P<a>{READ})\s*;[ \t]*\n[ \t]*if\s*\(\s*(?P=t)\s*<\s*(?P<b>{READ})\s*\)\s*\n?[ \t]*\{{\s*(?P=b)\s*=\s*(?P=t)\s*;\s*\}}[ \t]*\n"))], MULTILINE);
    let mut out = vec![];
    for hit in finditer(&shape, &clean, span.0, span.1) {
        let t = grp(&clean, &hit, 2).unwrap();
        let (a, b) = (strip(&source[hit[6].unwrap()..hit[7].unwrap()]), strip(&source[hit[8].unwrap()..hit[9].unwrap()]));
        if !fl.iter().any(|f| f == t) || mention(t).find_all(body).len() != 4 { continue; }
        let i = grp(&clean, &hit, 1).unwrap();
        let text = join(&[i, &cs("if ("), b, &cs(" > "), a, &cs(")\n"), i, &cs("{\n"), i, &cs("  "), b, &cs(" = "), a, &cs(";\n"), i, &cs("}\n")]);
        let child = join(&[&source[..hit[0].unwrap()], &text, &source[hit[1].unwrap()..]]);
        let child = sub(&decl_re(t, false), &[], &child, 1);
        out.push((cs(FAMILY_MIN), child));
    }
    out
}

fn products(source: &[char], span: (usize, usize)) -> Option<Vec<Cand>> {
    let clean = blank(source);
    let body = &clean[span.0..span.1];
    let fl = floats(body);
    let shape = rx(&[&cs(&format!(
        r"^(?P<i>[ \t]*)(?P<v>{IDENT})\s*=\s*(?P<x>{READ})\s*\*\s*(?P=v)\s*;[ \t]*\n(?P<store>[ \t]*(?P<f>{READ})\s*=\s*(?P=v)\s*;[ \t]*\n)"))], MULTILINE);
    let mut out = vec![];
    let mut used: Vec<Vec<char>> = vec![];
    for c in rx(&[&cs(IDENT)], 0).find_all(body) {
        let g = grp(body, &c, 0).unwrap().to_vec();
        if !used.contains(&g) { used.push(g); }
    }
    for hit in finditer(&shape, &clean, span.0, span.1) {
        let v = grp(&clean, &hit, 2).unwrap();
        if !fl.iter().any(|f| f == v) { continue; }
        let Some(stop) = close_at(&clean, hit[1].unwrap()) else { continue };
        let men = mention(v);
        let later = if stop > span.1 { None } else { finditer(&men, &clean, stop, span.1).into_iter().next() };
        if let Some(l) = &later {
            let ok = rx(&[&escape(v), &cs(r"\s*=(?!=)")], 0).match_at(&clean[l[0].unwrap()..], 0).is_some();
            if !ok { continue; }
        }
        let fresh = (0..100).map(|n| if n > 0 { format!("product_{n}") } else { "product".to_string() }).find(|f| !used.contains(&cs(f)))?;
        let fresh = cs(&fresh);
        let mut edits: Vec<(usize, usize, Vec<char>)> = vec![(hit[4].unwrap(), hit[5].unwrap(), fresh.clone())];
        let store = hit[8].unwrap();
        for m in finditer(&men, &clean, store, stop) {
            edits.push((m[0].unwrap(), m[1].unwrap(), fresh.clone()));
        }
        edits.sort_by(|a, b| b.cmp(a));
        let mut child = source.to_vec();
        for (a, b, t) in edits { child = join(&[&child[..a], &t, &child[b..]]); }
        let decl = decl_re(v, true).search(&child[span.0..], 0)?;
        let at = span.0 + decl[1].unwrap();
        let indent = grp(&child[span.0..], &decl, 1).unwrap().to_vec();
        child = join(&[&child[..at], &indent, &cs("f32 "), &fresh, &cs(";\n"), &child[at..]]);
        out.push((cs(FAMILY_PRODUCT), child));
    }
    Some(out)
}

/// `variants(source, name)`; `None`: Python would raise (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<Cand>> {
    let Some(span) = span_of(source, name) else { return Some(vec![]) };
    let (mins, prods) = (min_clamps(source, span), products(source, span)?);
    let mut out: Vec<Cand> = vec![];
    if !mins.is_empty() && !prods.is_empty() {
        let both = &mins[0].1;
        if let Some(again) = span_of(both, name) {
            let more = products(both, again)?;
            if let Some(m) = more.first() { out.push((cs(FAMILY_PRODUCT), m.1.clone())); }
        }
    }
    out.extend(mins);
    out.extend(prods);
    let mut unique: Vec<Cand> = vec![];
    for (f, c) in out {
        if c != source && !unique.iter().any(|u| u.1 == c) { unique.push((f, c)); }
    }
    unique.truncate(LIMIT);
    Some(unique)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "float_clamp_reads.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(r) => list(&r, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
