//! running_total_cursor.py: a size summed into a call, and the pointer cursor after it, kept in one variable.
//! Complete; `None` (`ni`) where Python raises (`find` failing on a rewritten source).
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, slice_from};
use super::wave3_m_util::{rstrip, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "running_total_cursor";
const IDENT: &str = r"[A-Za-z_]\w*";
const SIMPLE: &str = r"(?:void\s*\*|char\s*\*|u8\s*\*|s8\s*\*|s32|u32|int|unsigned\s+int|unsigned|long|unsigned\s+long)";
const LIMIT: usize = 3;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn squeeze(t: &[char]) -> Text {
    // re.sub(r'\s+', ' ', t)
    let mut out = vec![];
    let mut in_space = false;
    for &c in t {
        if crate::scan::py_isspace(c) {
            if !in_space {
                out.push(' ');
            }
            in_space = true;
        } else {
            out.push(c);
            in_space = false;
        }
    }
    out
}

/// `_declared(clean, start, end, name)`.
fn declared(clean: &[char], start: usize, end: usize, name: &[char]) -> Option<Text> {
    let pat = re_m(&format!(r"^[ \t]*({SIMPLE})[ \t]*(?<![\w])\**{}[ \t]*;", esc(name)));
    let region = slice(clean, start, end);
    let hit = pat.search(region, 0)?;
    Some(squeeze(&region[hit[2].unwrap()..hit[3].unwrap()]))
}

fn words(text: &[char], name: &[char]) -> Vec<usize> {
    re(&format!(r"(?<![\w.]){}(?!\w)", esc(name))).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

fn in_loop(clean: &[char], start: usize, at: usize) -> bool {
    let (mut depth, mut i) = (0i64, at);
    let loopy = re(r"(?:\bdo|\bfor\s*\([^;{}]*\)|\bwhile\s*\([^;{}]*\))$");
    let forp = re(r"\bfor\s*\(");
    while i > start {
        i -= 1;
        if clean[i] == '}' {
            depth += 1;
        } else if clean[i] == '{' {
            if depth == 0 {
                let head = rstrip(slice(clean, start.max(i.saturating_sub(80)), i));
                let tailing = &head[head.len().saturating_sub(60)..];
                if loopy.search(head, 0).is_some() || forp.search(tailing, 0).is_some() {
                    return true;
                }
            } else {
                depth -= 1;
            }
        }
    }
    false
}

fn pointer_ok(kind: &[char]) -> bool {
    !(kind.last() == Some(&'*') && re(r"(?:void|char|u8|s8)").match_at(kind, 0).is_none())
}

/// `_collapse_chain(source, span)`: `Err` where Python raises, `Ok(None)` for `None`.
fn collapse_chain(source: &[char], span: Option<(usize, usize)>) -> Result<Option<Text>, ()> {
    let (body_start, body_end) = span.ok_or(())?;
    let clean = blank(source);
    let link_re = re_m(&format!(
        r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\+[ \t]*([^;{{}}=\n]+);[ \t]*\n"
    ));
    for link in finditer(&link_re, &clean, body_start, body_end) {
        let indent = &clean[link[2].unwrap()..link[3].unwrap()];
        let k = &clean[link[4].unwrap()..link[5].unwrap()];
        let j = &clean[link[6].unwrap()..link[7].unwrap()];
        let expr = &clean[link[8].unwrap()..link[9].unwrap()];
        let (ls, le) = (link[0].unwrap(), link[1].unwrap());
        if k == j || re(&format!(r"(?<![\w.]){}\b", esc(k))).search(expr, 0).is_some() || expr.contains(&'=') {
            continue;
        }
        let (kk, kj) = (declared(&clean, body_start, body_end, k), declared(&clean, body_start, body_end, j));
        let (Some(kk), Some(kj)) = (kk, kj) else { continue };
        if kk != kj || !pointer_ok(&kj) {
            continue;
        }
        let before = slice(&clean, body_start, ls);
        let after = slice(&clean, le, body_end);
        let decl = re_m(&format!(r"^[ \t]*{SIMPLE}[ \t]*\**{}[ \t]*;[ \t]*\n", esc(k))).search(before, 0);
        let Some(decl) = decl else { continue };
        if words(before, k).len() != 1 || !words(after, j).is_empty() || in_loop(&clean, body_start, ls) {
            continue;
        }
        let mut out = slice(source, 0, body_start + decl[0].unwrap()).to_vec();
        out.extend_from_slice(slice(source, body_start + decl[1].unwrap(), ls));
        out.extend(cs(&format!("{}{} += {};\n", st(indent), st(j), st(strip(expr)))));
        let rest = slice_from(source, le);
        let pat = re(&format!(r"(?<![\w.]){}(?!\w)", esc(k)));
        let mut last = 0;
        for m in pat.find_all(rest) {
            out.extend_from_slice(&rest[last..m[0].unwrap()]);
            out.extend_from_slice(j);
            last = m[1].unwrap();
        }
        out.extend_from_slice(&rest[last..]);
        return Ok(Some(out));
    }
    Ok(None)
}

/// `_terms(text)`: the terms of a left-nested sum, or `None`.
fn terms(text: &[char]) -> Option<Vec<Text>> {
    let mut text = strip(text).to_vec();
    while text.first() == Some(&'(') && close_paren(&text, 0) == Some(text.len()) {
        text = strip(&text[1..text.len() - 1]).to_vec();
    }
    let (mut depth, mut cut) = (0i64, None);
    for i in (0..text.len()).rev() {
        let c = text[i];
        depth += (c == ')') as i64 - (c == '(') as i64;
        if depth == 0 && c == '+' && (i == 0 || (text[i - 1] != '+' && text[i - 1] != '-')) {
            cut = Some(i);
            break;
        }
    }
    let Some(cut) = cut else {
        // `text.replace('++', '')` then no `+`
        let mut plain = vec![];
        let mut i = 0;
        while i < text.len() {
            if text[i] == '+' && i + 1 < text.len() && text[i + 1] == '+' {
                i += 2;
            } else {
                plain.push(text[i]);
                i += 1;
            }
        }
        return if !text.is_empty() && !plain.contains(&'+') { Some(vec![text]) } else { None };
    };
    let mut head = terms(&text[..cut])?;
    let tail = strip(&text[cut + 1..]).to_vec();
    let flat = super::csource::sub(&re(r"\([^()]*\)"), &tail, &[]);
    if tail.is_empty() || re(r"\+(?!\+)").search(&flat, 0).is_some() {
        return None;
    }
    head.push(tail);
    Some(head)
}

/// `_sum_to_variable(source, span)`.
fn sum_to_variable(source: &[char], span: Option<(usize, usize)>) -> Result<Option<Text>, ()> {
    let span = span.ok_or(())?;
    let clean = blank(source);
    let call_re = re_m(&format!(r"^([ \t]*)({IDENT})[ \t]*=[ \t]*({IDENT})[ \t]*\("));
    let number = re(r"^(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*$");
    let semi = re(r"\s*;");
    for call in finditer(&call_re, &clean, span.0, span.1) {
        let indent = &clean[call[2].unwrap()..call[3].unwrap()];
        let p = &clean[call[4].unwrap()..call[5].unwrap()];
        let callee = &clean[call[6].unwrap()..call[7].unwrap()];
        let cstart = call[0].unwrap();
        let open_at = call[1].unwrap() - 1;
        let Some(end) = close_paren(&clean, open_at) else { continue };
        if end == 0 || (clean.get(end) != Some(&';') && semi.match_at(slice_from(&clean, end), 0).is_none()) {
            continue;
        }
        let mut comma = None;
        let mut depth = 0i64;
        for i in open_at + 1..end.saturating_sub(1) {
            let c = clean[i];
            depth += (c == '(') as i64 - (c == ')') as i64;
            if depth == 0 && c == ',' {
                comma = Some(i);
                break;
            }
        }
        let Some(comma) = comma else { continue };
        let first = slice(source, open_at + 1, comma);
        let Some(ts) = terms(first) else { continue };
        if ts.len() < 4 {
            continue;
        }
        let joined: Text = ts.iter().filter(|t| t.first() != Some(&'(')).flatten().copied().collect();
        if re(&format!(r"\b{IDENT}\s*\(")).search(&joined, 0).is_some() {
            continue;
        }
        let lits: Vec<usize> = (0..ts.len()).filter(|&i| number.match_at(strip(&ts[i]), 0).is_some()).collect();
        if lits.len() != 1 || re(IDENT).find_all(first).iter().any(|m| &first[m[0].unwrap()..m[1].unwrap()] == p) {
            continue;
        }
        let Some(kind) = declared(&clean, span.0, span.1, p) else { continue };
        if !pointer_ok(&kind) {
            continue;
        }
        let mut ordered: Vec<&Text> = vec![&ts[lits[0]]];
        ordered.extend(ts.iter().enumerate().filter(|(i, _)| *i != lits[0]).map(|(_, t)| t));
        let (mut depth, mut i) = (0i64, cstart);
        while i > span.0 {
            i -= 1;
            if clean[i] == '}' {
                depth += 1;
            } else if clean[i] == '{' {
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
        let top = match super::csource::find_char(source, '\n', i) {
            -1 => 0,
            n => n as usize + 1,
        };
        if !words(slice(&clean, top, cstart), p).is_empty() || in_loop(&clean, span.0, cstart) {
            continue;
        }
        let (ind, ps) = (st(indent), st(p));
        let rest = slice(source, comma, end);
        let steps: String = ordered[1..ordered.len() - 1].iter().map(|t| format!("{ind}{ps} += {};\n", st(strip(t)))).collect();
        let head = format!("{ind}{ps} = (__typeof__ ({ps})) {};\n", st(strip(ordered[0])));
        let call_text = format!("{ind}{ps} = {}({ps} + {}", st(callee), st(strip(ordered[ordered.len() - 1])));
        let mut out = slice(source, 0, top).to_vec();
        out.extend(cs(&head));
        out.extend_from_slice(slice(source, top, cstart));
        out.extend(cs(&steps));
        out.extend(cs(&call_text));
        out.extend_from_slice(rest);
        out.extend_from_slice(slice_from(source, end));
        return Ok(Some(out));
    }
    Ok(None)
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let mut chained = source.to_vec();
    for _ in 0..12 {
        match collapse_chain(&chained, find(&chained, name)).ok()? {
            Some(again) => chained = again,
            None => break,
        }
    }
    let summed = sum_to_variable(source, Some(span)).ok()?;
    let both = if chained != source { sum_to_variable(&chained, find(&chained, name)).ok()? } else { None };
    let chain_only = if chained != source { Some(chained) } else { None };
    let mut texts: Vec<Text> = vec![];
    for t in [both, chain_only, summed].into_iter().flatten() {
        if !t.is_empty() && t != source && !texts.contains(&t) {
            texts.push(t);
        }
    }
    Some(texts.into_iter().take(LIMIT).map(|t| (FAMILY.to_string(), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "running_total_cursor.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        "running_total_cursor._terms" => Some(opt(terms(&text(a[0])), |v| list(&v, |t| s(t)))),
        _ => None,
    }
}
