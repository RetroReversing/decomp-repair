//! target_string_repairs.py: a string literal written as the symbol the target loads in its place.
//! `verified_variants` takes `read_data` as a closure `(symbol, length) -> Option<bytes>` (the project's data reader lives in
//! Python); its generator's WRAPPERS stand-in answers from a table of `[symbol, text]` pairs (the text plus a NUL, cut to `length`).
use super::csource::{blank, find, rfind_char};
use super::integer_repair_support::edit;
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip};
use crate::pyre::DOTALL;
use super::{cs, rx};
use crate::scan::py_isspace;

const FAMILY: &str = "target_string_symbol";
const VERIFIED_FAMILY: &str = "verified_rom_string_symbol";
type S = Vec<char>;

fn chars(s: &str) -> S {
    s.chars().collect()
}

fn word_in(sym: &[char], text: &[char]) -> bool {
    let s: String = sym.iter().collect();
    re(&format!(r"\b{s}\b")).search(text, 0).is_some()
}

/// `variants(source, name, asm)`.
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    if asm.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let opening = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0);
    let end = opening.and_then(|o| close(&clean, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let string = re(r#""(?:[^"\\\n]|\\.)*""#);
    let literals: Vec<(usize, usize)> = finditer(&string, source, opening, end)
        .iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .filter(|&(a, b)| clean[a..b].iter().all(|&c| py_isspace(c)))
        .collect();
    if literals.is_empty() || literals.len() > 4 {
        return vec![];
    }
    let mut symbols: Vec<S> = vec![];
    for m in finditer(&re(r"%(?:hi|lo)\(\s*([A-Za-z_]\w*)\s*\)"), asm, 0, asm.len()) {
        let g = group(asm, &m, 1).to_vec();
        if !symbols.contains(&g) {
            symbols.push(g);
        }
    }
    let unknown: Vec<S> = symbols.into_iter().filter(|s| !word_in(s, source)).collect();
    if unknown.len() != literals.len() {
        return vec![];
    }
    let mut pairs: Vec<(&(usize, usize), &S)> = literals.iter().zip(unknown.iter()).collect();
    pairs.sort_by_key(|p| std::cmp::Reverse(p.0 .0));
    let mut text = source.to_vec();
    for ((a, b), symbol) in pairs {
        let mut out = text[..*a].to_vec();
        out.extend_from_slice(symbol);
        out.extend_from_slice(&text[*b..]);
        text = out;
    }
    let line = (rfind_char(&text, '\n', span.0) + 1) as usize;
    let mut out = text[..line].to_vec();
    for s in &unknown {
        out.extend(chars("extern char "));
        out.extend_from_slice(s);
        out.extend(chars("[];\n"));
    }
    out.extend_from_slice(&text[line..]);
    vec![(chars(FAMILY), out)]
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

/// `verified_variants(source, name, header, rows, read_data)`; `rows` are `(mark, target, candidate)`.
pub fn verified_variants(
    source: &[char],
    name: &[char],
    header: &[char],
    rows: &[(S, S, S)],
    read_data: &dyn Fn(&str, usize) -> Option<Vec<u8>>,
) -> Vec<(S, S)> {
    if !source.contains(&'"') {
        return vec![];
    }
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let hi = span.1.min(clean.len());
    let Some(opening) = clean[span.0.min(hi)..hi].iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let mut literals: Vec<(Vec<u8>, Vec<(usize, usize)>)> = vec![];
    let cos = rx(&[&cs(r#"//[^\n]*|/\*.*?\*/|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'"#)], DOTALL);
    for hit in finditer(&cos, source, opening, span.1) {
        let (a, b) = (hit[0].unwrap(), hit[1].unwrap());
        let value = &source[a..b];
        if value.len() < 3 || value.len() > 97 || value[0] != '"' || value[value.len() - 1] != '"' {
            continue;
        }
        if !value[1..value.len() - 1].iter().all(|&c| (' '..='~').contains(&c) && c != '"' && c != '\\') {
            continue;
        }
        let before = rstrip(&clean[opening..a.max(opening)]).last().copied();
        let after = lstrip(&clean[b.min(span.1)..span.1]).first().copied();
        if !matches!(before, Some('(') | Some(',')) || !matches!(after, Some(')') | Some(',')) {
            continue;
        }
        let mut payload: Vec<u8> = value[1..value.len() - 1].iter().map(|&c| c as u8).collect();
        payload.push(0);
        match literals.iter_mut().find(|(p, _)| *p == payload) {
            Some((_, v)) => v.push((a, b)),
            None => literals.push((payload, vec![(a, b)])),
        }
    }
    if literals.is_empty() {
        return vec![];
    }
    let hi_re = full(r"lui\s+(\$\w+),\s*%hi\(([\w?]+)\)");
    let lo_re = full(r"addiu\s+(\$\w+),\s*(\$\w+),\s*%lo\(([\w?]+)\)");
    let ident = full(r"[A-Za-z_]\w*");
    let mut references: Vec<(S, usize)> = vec![];
    let jump = |t: &[char]| ["jal ", "jr ", "j "].iter().any(|p| t.starts_with(&chars(p)));
    for (i, (mark, target, candidate)) in rows.iter().enumerate() {
        if mark.as_slice() == [' '] {
            continue;
        }
        let (Some(wanted), Some(local)) = (hi_re.match_at(target, 0), hi_re.match_at(candidate, 0)) else { continue };
        let symbol = group(target, &wanted, 2).to_vec();
        if group(candidate, &local, 2) != chars("?local").as_slice()
            || ident.match_at(&symbol, 0).is_none()
            || symbol.starts_with(&chars("jtbl_"))
        {
            continue;
        }
        let wreg = group(target, &wanted, 1);
        let lreg = group(candidate, &local, 1);
        for (_, next_target, next_candidate) in rows.iter().skip(i + 1).take(4) {
            let (low, low_local) = (lo_re.match_at(next_target, 0), lo_re.match_at(next_candidate, 0));
            let ok = match (&low, &low_local) {
                (Some(l), Some(ll)) => {
                    group(next_target, l, 1) == wreg
                        && group(next_target, l, 2) == wreg
                        && group(next_target, l, 3) == symbol.as_slice()
                        && group(next_candidate, ll, 1) == lreg
                        && group(next_candidate, ll, 2) == lreg
                        && group(next_candidate, ll, 3) == chars("?local").as_slice()
                }
                _ => false,
            };
            if !ok {
                if jump(next_target) || jump(next_candidate) {
                    break;
                }
                continue;
            }
            match references.iter_mut().find(|(s, _)| *s == symbol) {
                Some((_, c)) => *c += 1,
                None => references.push((symbol.clone(), 1)),
            }
            break;
        }
    }
    let mut context = clean.clone();
    context.push('\n');
    context.extend_from_slice(header);
    let mut bindings: Vec<(Vec<u8>, Vec<S>)> = vec![];
    for (symbol, count) in &references {
        if word_in(symbol, &context) {
            continue;
        }
        let sym: String = symbol.iter().collect();
        for (payload, spans) in &literals {
            if *count == spans.len() && read_data(&sym, payload.len()).as_deref() == Some(payload.as_slice()) {
                match bindings.iter_mut().find(|(p, _)| p == payload) {
                    Some((_, v)) => v.push(symbol.clone()),
                    None => bindings.push((payload.clone(), vec![symbol.clone()])),
                }
            }
        }
    }
    let mut out = vec![];
    for (payload, symbols) in &bindings {
        if symbols.len() != 1 {
            continue;
        }
        let mut decl = chars("extern const char ");
        decl.extend_from_slice(&symbols[0]);
        decl.extend(chars("[];\n"));
        let mut edits = vec![(span.0, span.0, decl)];
        let spans = &literals.iter().find(|(p, _)| p == payload).unwrap().1;
        edits.extend(spans.iter().map(|&(a, b)| (a, b, symbols[0].clone())));
        out.push((chars(VERIFIED_FAMILY), edit(source, &edits)));
    }
    out.truncate(4);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "target_string_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        "target_string_repairs.verified_variants" => {
            let rows: Vec<(S, S, S)> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            let table: Vec<(String, Vec<u8>)> = items(a[4])
                .iter()
                .map(|r| {
                    let p = items(r);
                    let mut v: Vec<u8> = text(p[1]).iter().map(|&c| c as u8).collect();
                    v.push(0);
                    (text(p[0]).iter().collect(), v)
                })
                .collect();
            let read = |sym: &str, n: usize| -> Option<Vec<u8>> {
                let mut v = table.iter().find(|(k, _)| k == sym).map(|(_, v)| v.clone()).unwrap_or_else(|| vec![0]);
                v.truncate(n);
                Some(v)
            };
            Some(list(&verified_variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows, &read), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
