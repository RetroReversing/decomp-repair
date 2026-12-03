//! stepped_byte_counter.py: a word counter stepped by one and tested under a byte (or halfword) mask, declared narrow.
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, re};
use super::scaffold_strip;
use super::cs;
use crate::pyre::Regex;
use std::sync::OnceLock;

type Text = Vec<char>;
type Hit = Vec<Option<usize>>;
const FOLD: &str = "stepped_byte_counter_fold";
const PAIR: &str = "stepped_byte_counter_pair";
const TEST: &str = "stepped_byte_counter_test";
const LIMIT: usize = 8;
const IDENT: &str = r"[A-Za-z_]\w*";
const WORD: &str = r"(?:s32|u32|int|unsigned\s+int|signed\s+int|long|unsigned\s+long)";

fn re_block() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| re(&format!(r"(?<=[;{{}}])(\s*)\{{\s*({IDENT}\s*=(?!=)[^{{}};]*;)\s*\}}")))
}

fn re_pair() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<![\w.>])({IDENT})\s*=\s*({IDENT})\s*([-+])\s*1\s*;\s*\2\s*=\s*\1\s*;(\s*)(?=if\s*\()"
        ))
    })
}

fn re_self() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(&format!(
            r"(?<![\w.>])(?:({IDENT})\s*(?:\+\+|--)|(?:\+\+|--)\s*({IDENT})|({IDENT})\s*=\s*\3\s*[-+]\s*1|({IDENT})\s*[-+]=\s*1)\s*;\s*(?=if\s*\()"
        ))
    })
}

fn txt(t: &[char]) -> String {
    t.iter().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    let mut out = vec![];
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}

/// Python's exception (a mask that `int(text, 0)` refuses) arrives as `Err`: the whole call is `ni`.
type R<T> = Result<T, ()>;

/// `_flat`: the function's single assignments taken out of the bare blocks opened fences leave.
fn flat(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    for _ in 0..16 {
        let Some(span) = find(&source, name) else { return source };
        let clean = blank(&source);
        let hits = finditer(re_block(), &clean, span.0, span.1);
        let Some(hit) = hits.first() else { return source };
        let (s0, e0) = (hit[0].unwrap(), hit[1].unwrap());
        source = cat(&[&source[..s0], &clean[hit[2].unwrap()..hit[3].unwrap()], &source[hit[4].unwrap()..hit[5].unwrap()], &source[e0..]]);
    }
    source
}

struct Masked {
    start: usize,
    end: usize,
    kind: Option<Text>,
    mask: Option<Text>,
}

fn masked_re(operand: &str) -> Regex {
    re(&format!(
        r"(?:\(\s*(u8|u16|s8|s16)\s*\)\s*(?:\(\s*{operand}\s*\)|{operand}(?!\w))|(?:\(\s*{operand}\s*\)|(?<![\w.>]){operand}(?!\w))\s*&\s*(0[xX][0-9A-Fa-f]+|\d+)[uU]?)"
    ))
}

fn to_masked(clean: &[char], m: &Hit) -> Masked {
    let g = |k: usize| match (m[2 * k], m[2 * k + 1]) {
        (Some(a), Some(b)) => Some(clean[a..b].to_vec()),
        _ => None,
    };
    Masked { start: m[0].unwrap(), end: m[1].unwrap(), kind: g(1), mask: g(2) }
}

fn masked_all(operand: &str, clean: &[char], lo: usize, hi: usize) -> Vec<Masked> {
    finditer(&masked_re(operand), clean, lo, hi).iter().map(|m| to_masked(clean, m)).collect()
}

fn masked_first(operand: &str, clean: &[char], lo: usize, hi: usize) -> Option<Masked> {
    let t = &clean[..hi.min(clean.len())];
    masked_re(operand).search(t, lo).map(|m| to_masked(clean, &m))
}

/// `_width`: `kind` or the width the mask names; `Err` where `int(mask, 0)` raises.
fn width(hit: &Masked) -> R<Option<String>> {
    if let Some(k) = &hit.kind {
        if !k.is_empty() {
            return Ok(Some(txt(k)));
        }
    }
    let mask = hit.mask.as_ref().ok_or(())?;
    let value: Option<u128> = if mask.len() > 1 && (mask[1] == 'x' || mask[1] == 'X') && mask[0] == '0' {
        let mut v: u128 = 0;
        let mut big = false;
        for c in &mask[2..] {
            let d = c.to_digit(16).ok_or(())? as u128;
            match v.checked_mul(16).and_then(|x| x.checked_add(d)) {
                Some(x) => v = x,
                None => big = true,
            }
        }
        if big { None } else { Some(v) }
    } else {
        if !mask.iter().all(|c| c.is_ascii_digit()) {
            return Err(());
        }
        if mask.len() > 1 && mask[0] == '0' {
            if mask.iter().all(|&c| c == '0') {
                Some(0)
            } else {
                return Err(());
            }
        } else {
            txt(mask).parse::<u128>().ok()
        }
    };
    Ok(match value {
        Some(0xFF) => Some("u8".into()),
        Some(0xFFFF) => Some("u16".into()),
        _ => None,
    })
}

/// `_condition`: the (start, end) inside the parentheses of the `if` at `at`.
fn condition(clean: &[char], at: usize) -> Option<(usize, usize)> {
    let paren = (at..clean.len()).find(|&i| clean[i] == '(')?;
    let end = close(clean, paren, '(', ')')?;
    Some((paren + 1, end - 1))
}

/// `_body`: (clean, span, opening) or `None`.
fn body(source: &[char], name: &[char]) -> Option<(Text, (usize, usize), usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    if clean[opening..span.1].contains(&'#') {
        return None;
    }
    Some((clean, span, opening))
}

/// `_declared`: the one `word var;` declaration of a local: (start, end, type start, type end).
fn declared(clean: &[char], opening: usize, end: usize, var: &[char]) -> Option<(usize, usize, usize, usize)> {
    let r = re(&format!(r"(?<=[;{{}}])\s*({WORD})\s+{}\s*;", txt(var)));
    let found: Vec<Hit> = finditer(&r, clean, 0, end).into_iter().filter(|h| h[0].unwrap() >= opening).collect();
    if found.len() == 1 {
        let h = &found[0];
        Some((h[0].unwrap(), h[1].unwrap(), h[2].unwrap(), h[3].unwrap()))
    } else {
        None
    }
}

/// `_narrow`: (source, the counter's name from here on) with the counter `var` narrow.
fn narrow(source: &[char], name: &[char], var: &[char], kind: &str) -> Option<(Text, Text)> {
    let (clean, span, opening) = body(source, name)?;
    let v = txt(var);
    if re(&format!(r"(?<![&\w])&\s*{v}\b")).search(&clean[opening..span.1], 0).is_some() {
        return None;
    }
    if let Some(local) = declared(&clean, opening, span.1, var) {
        return Some((cat(&[&source[..local.2], &cs(kind), &source[local.3..]]), var.to_vec()));
    }
    if re(&format!(r"[(,]\s*{WORD}\s+{v}\s*(?=[,)])")).search(&clean[span.0..opening], 0).is_none() {
        return None;
    }
    let copy = format!("{v}_{kind}");
    if re(&format!(r"\b{copy}\b")).search(&clean, 0).is_some() {
        return None;
    }
    let mut text = source[opening + 1..span.1].to_vec();
    let region = &clean[opening + 1..span.1];
    let uses = finditer(&re(&format!(r"(?<![\w.>])(?<!->){v}\b")), region, 0, region.len());
    for hit in uses.iter().rev() {
        text = cat(&[&text[..hit[0].unwrap()], &cs(&copy), &text[hit[1].unwrap()..]]);
    }
    let out = cat(&[&source[..opening + 1], &cs(&format!("\n    {kind} {copy} = {v};")), &text, &source[span.1..]]);
    Some((out, cs(&copy)))
}

type Pairs = Vec<(&'static str, Text)>;

/// `_pairs`: `t = v - 1; v = t; if (.. (t & 0xFF) ..)` written as the narrow counter.
fn pairs(source: &[char], name: &[char]) -> R<Pairs> {
    let mut out: Pairs = vec![];
    let Some((clean, span, opening)) = body(source, name) else { return Ok(out) };
    for hit in finditer(re_pair(), &clean, opening, span.1) {
        let g = |k: usize| clean[hit[2 * k].unwrap()..hit[2 * k + 1].unwrap()].to_vec();
        let (temp, value, op) = (g(1), g(2), g(3));
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let where_ = condition(&clean, h1);
        let Some(where_) = where_ else { continue };
        if temp == value {
            continue;
        }
        let tests = masked_all(&txt(&temp), &clean, where_.0, where_.1);
        let decl = declared(&clean, opening, span.1, &temp);
        if tests.len() != 1 || decl.is_none() {
            continue;
        }
        let decl = decl.unwrap();
        let test = &tests[0];
        let Some(kind) = width(test)? else { continue };
        let region = &clean[opening..span.1];
        let uses = finditer(&re(&format!(r"(?<![\w.>]){}\b", txt(&temp))), region, 0, region.len()).len();
        if uses != 4 {
            continue;
        }
        let gap_end = hit[9].unwrap();
        let mut text = cat(&[&source[..h0], &source[gap_end..test.start]]);
        text.extend(op.iter().chain(op.iter()));
        text.extend_from_slice(&value);
        text.extend_from_slice(&source[test.end..]);
        let text = cat(&[&text[..decl.0], &text[decl.1..]]);
        if let Some(n) = narrow(&text, name, &value, &kind) {
            out.push((FOLD, n.0));
        }
        let text = cat(&[&source[..test.start], &temp, &source[test.end..]]);
        let text = cat(&[&text[..decl.2], &cs(&kind), &text[decl.3..]]);
        if let Some(n) = narrow(&text, name, &value, &kind) {
            out.push((PAIR, n.0));
        }
    }
    Ok(out)
}

/// `_tests`: a counter stepped inside the masked test, or by the statement before it.
fn tests(source: &[char], name: &[char]) -> R<Pairs> {
    let mut out: Pairs = vec![];
    let Some((clean, span, opening)) = body(source, name) else { return Ok(out) };
    let mut found: Vec<(Text, Masked)> = vec![];
    let region = &clean[opening..span.1];
    let step_re = re(&format!(r"(?:\+\+|--)\s*({IDENT})"));
    for guard in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let Some(where_) = condition(&clean, opening + guard[0].unwrap()) else { continue };
        for hit in masked_all(&format!(r"(?:\+\+|--)\s*{IDENT}"), &clean, where_.0, where_.1) {
            let inner = &clean[hit.start..hit.end];
            let m = step_re.search(inner, 0).ok_or(())?;
            found.push((inner[m[2].unwrap()..m[3].unwrap()].to_vec(), hit));
        }
    }
    for step in finditer(re_self(), &clean, opening, span.1) {
        let var = (1..=4)
            .find_map(|k| step[2 * k].map(|a| clean[a..step[2 * k + 1].unwrap()].to_vec()))
            .ok_or(())?;
        let Some(where_) = condition(&clean, step[1].unwrap()) else { continue };
        if let Some(hit) = masked_first(&txt(&var), &clean, where_.0, where_.1) {
            found.push((var, hit));
        }
    }
    for (var, hit) in found {
        let Some(kind) = width(&hit)? else { continue };
        let piece = &source[hit.start..hit.end];
        let m = re(&format!(r"(?:\+\+|--)?\s*{}", txt(&var))).search(piece, 0).ok_or(())?;
        let inner = super::csource::strip(&piece[m[0].unwrap()..m[1].unwrap()]).to_vec();
        let text = cat(&[&source[..hit.start], &inner, &source[hit.end..]]);
        if let Some(n) = narrow(&text, name, &var, &kind) {
            out.push((TEST, n.0));
        }
    }
    Ok(out)
}

/// `variants(source, name, header='')`; `None` is `ni` (Python raises or defers to scaffold_strip's own `ni`).
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let mut bases: Vec<Text> = vec![];
    let un = scaffold_strip::unfence(source, name).filter(|x| !x.is_empty()).unwrap_or_else(|| source.to_vec());
    bases.push(flat(&un, name));
    if let Some(plain) = scaffold_strip::plain(source, name, header)?.filter(|x| !x.is_empty()) {
        let f = flat(&plain, name);
        if !bases.contains(&f) {
            bases.push(f);
        }
    }
    let mut out: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for base in &bases {
        let mut all = pairs(base, name).ok()?;
        all.extend(tests(base, name).ok()?);
        for (family, text) in all {
            if !seen.contains(&text) {
                seen.push(text.clone());
                out.push((family.to_string(), text));
            }
        }
    }
    out.truncate(LIMIT);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "stepped_byte_counter.variants" => {
            let ffi = a.iter().any(|s| s.starts_with("u:") || s.contains("[u:") || s.contains(",u:"));
            if a.len() < 2 || a[0] == "none" || a[1] == "none" || (ffi && (!a[0].starts_with("u:") || !a[1].starts_with("u:"))) {
                return Some("ni".into());
            }
            let header = a.get(2).map(|x| text(x)).unwrap_or_default();
            let v = variants(&text(a[0]), &text(a[1]), &header)?;
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}
