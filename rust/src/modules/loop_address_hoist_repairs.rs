//! loop_address_hoist_repairs.py: a repeated `&global` argument read once into a local pointer, in several scopes.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::MULTILINE;
use crate::scan::py_isspace;

const LIMIT: usize = 16;
const EARLIER: usize = 2;
const USES: usize = 3;
const SYMBOLS: usize = 3;
const PREFIX: &str = "hoist_";

type Span = (usize, usize);

/// `_python_match(text, at, open_, close)`: index closing the bracket at `at`, or -1.
pub fn bracket(text: &[char], at: usize, o: char, c: char) -> isize {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == o) as i64 - (text[i] == c) as i64;
        if depth == 0 { return i as isize; }
    }
    -1
}

fn next(text: &[char], mut at: usize) -> usize {
    while at < text.len() && py_isspace(text[at]) { at += 1; }
    at
}

fn rfind_in(t: &[char], ch: char, lo: usize, hi: usize) -> Option<usize> { rfind_ch(t, ch, lo, hi) }

pub fn loops_of(clean: &[char], start: usize, end: usize) -> Vec<Span> {
    let mut found: Vec<Span> = vec![];
    let slice = &clean[start..end];
    for m in rx(&[&cs(r"\bdo\s*\{")], 0).find_all(slice) {
        let close = bracket(clean, start + m[1].unwrap() - 1, '{', '}');
        let tail = if close > 0 { rx(&[&cs(r"\s*while\s*\([^;]*\)\s*;")], 0).match_at(clean, close as usize + 1) } else { None };
        if let Some(t) = tail { found.push((start + m[0].unwrap(), t[1].unwrap())); }
    }
    for m in rx(&[&cs(r"\b(?:for|while)\s*\(")], 0).find_all(slice) {
        let at = start + m[1].unwrap() - 1;
        let close = bracket(clean, at, '(', ')');
        let after = if close > 0 { next(clean, close as usize + 1) } else { clean.len() };
        if after < end && clean[after] == '{' {
            let body = bracket(clean, after, '{', '}');
            if body > 0 { found.push((start + m[0].unwrap(), body as usize + 1)); }
        }
    }
    let label_re = rx(&[&cs(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)")], MULTILINE);
    for m in label_re.find_all(slice) {
        let label = grp(slice, &m, 1).unwrap();
        if ["default", "public", "private", "protected"].iter().any(|k| cs(k) == label) { continue; }
        let me = start + m[1].unwrap();
        let g = rx(&[&cs(r"\bgoto\s+"), label, &cs(r"\s*;")], 0);
        let gotos = g.find_all(&clean[me..end]);
        let Some(last) = gotos.last() else { continue };
        let mut stop = me + last[1].unwrap();
        let after = next(clean, stop);
        if after < end && clean[after] == '}' {
            if let Some(opening) = rfind_in(clean, '{', me, after) {
                if opening > 0 && bracket(clean, opening, '{', '}') == after as isize { stop = after + 1; }
            }
        }
        found.push((start + m[0].unwrap(), stop));
    }
    found.sort();
    found.dedup();
    found
}

fn anchors(clean: &[char], at: usize) -> Vec<usize> {
    let mut result = vec![at];
    let nl = |hi: usize| rfind_in(clean, '\n', 0, hi).map_or(0, |p| p + 1);
    let mut line = nl(at);
    let full = [cs(r"[ \t]*[^\s{}#:][^{}]*;[ \t]*")];
    let first = rx(&[&cs(r"[ \t]*(?:return|goto|break|continue)\b")], 0);
    for _ in 0..EARLIER {
        if line == 0 { break; }
        let previous = nl(line - 1);
        let text = &clean[previous..line - 1];
        if fullmatch(&[&full[0]], 0, text).is_none() || first.match_at(text, 0).is_some() { break; }
        result.push(previous);
        line = previous;
    }
    result
}

fn declared(clean: &[char], before: usize, symbol: &[char]) -> Option<Vec<char>> {
    let re = rx(&[&cs(r"^[ \t]*extern\s+([^;()=\[\]*]+?)\s+"), symbol, &cs(r"\s*;")], MULTILINE);
    let hay = &clean[..before];
    let bad = rx(&[&cs(r"\b(?:volatile|struct|union|enum)\b")], 0);
    for m in re.find_all(hay) {
        let parts: Vec<&[char]> = grp(hay, &m, 1).unwrap().split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
        let kind: Vec<char> = parts.join(&' ');
        if bad.search(&kind, 0).is_none() { return Some(kind); }
    }
    None
}

fn edit(text: &[char], mut edits: Vec<(usize, usize, Vec<char>)>) -> Vec<char> {
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1))); // stable, like sorted(reverse=True)
    let mut t = text.to_vec();
    for (at, stop, new) in edits { t = join(&[&t[..at], &new, &t[stop..]]); }
    t
}

/// `variants(source, name)`: `('loop_address_hoist', text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((start, end)) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', start, end) else { return vec![] };
    if find_sub(&clean[start..end], &cs(PREFIX), 0).is_some() { return vec![]; }
    let body = &clean[opening..end];
    let loops = loops_of(&clean, opening, end);
    let mut counts: Vec<(Vec<char>, Vec<Span>)> = vec![];
    for m in rx(&[&cs(r"&[ \t]*([A-Za-z_]\w*)\b")], 0).find_all(body) {
        let at = opening + m[0].unwrap();
        let me = opening + m[1].unwrap();
        let before = rstrip(&clean[..at]).last().copied();
        let nx = next(&clean, me);
        let after = if nx < end { Some(clean[nx]) } else { None };
        if matches!(before, Some('(') | Some(',')) && matches!(after, Some(',') | Some(')')) {
            let sym = grp(body, &m, 1).unwrap().to_vec();
            match counts.iter_mut().find(|c| c.0 == sym) {
                Some(c) => c.1.push((at, me)),
                None => counts.push((sym, vec![(at, me)])),
            }
        }
    }
    let mut result: Vec<(Vec<char>, Vec<char>)> = vec![];
    let line_end = find_ch(&clean, '\n', opening, clean.len());
    counts.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    for (symbol, uses) in counts.into_iter().take(SYMBOLS) {
        let kind = declared(&clean, start, &symbol);
        let local = rx(&[&cs(r"\b[A-Za-z_]\w*[ \t*]+\**"), &symbol, &cs(r"\s*[;=,\[]")], 0).search(&clean[opening..end], 0).is_some();
        let (Some(kind), Some(line_end)) = (kind, line_end) else { continue };
        if uses.len() < USES || local { continue; }
        for text in scopes(source, &clean, (start, end), &loops, &symbol, &kind, &uses, line_end) {
            if text != source && !result.iter().any(|r| r.1 == text) { result.push((cs("loop_address_hoist"), text)); }
        }
    }
    result.truncate(LIMIT);
    result
}

fn scopes(source: &[char], clean: &[char], span: Span, loops: &[Span], symbol: &[char], kind: &[char], uses: &[Span], line_end: usize) -> Vec<Vec<char>> {
    let (start, end) = span;
    let pointer = join(&[&cs(PREFIX), symbol]);
    let declaration = (line_end + 1, line_end + 1, join(&[&cs("    "), kind, &cs(" *"), &pointer, &cs(";\n")]));
    let inside = |u: Span, r: Span| r.0 <= u.0 && u.1 <= r.1;
    let nested = |u: Span| loops.iter().filter(|&&r| inside(u, r)).count() > 1;
    let outer = |r: Span| !loops.iter().any(|&q| q != r && q.0 <= r.0 && r.1 <= q.1);
    let _ = (start, end);
    let build = |chosen: &[Span], anchor: usize| -> Option<Vec<char>> {
        if chosen.len() < 2 { return None; }
        let line = rfind_in(clean, '\n', 0, anchor).map_or(0, |p| p + 1);
        let ind = rx(&[&cs(r"[ \t]*")], 0).match_at(&clean[line..], 0).unwrap();
        let indent = &clean[line..line + ind[1].unwrap()];
        let mut edits = vec![declaration.clone(), (line, line, join(&[indent, &pointer, &cs(" = &"), symbol, &cs(";\n")]))];
        for &(a, b) in chosen { edits.push((a, b, pointer.clone())); }
        Some(edit(source, edits))
    };
    let first = |chosen: &[Span]| -> usize {
        loops.iter().find(|&&r| inside(chosen[0], r) && outer(r)).map_or(chosen[0].0, |r| r.0)
    };
    let flat: Vec<Span> = uses.iter().copied().filter(|&u| !nested(u)).collect();
    let mut options = vec![build(uses, first(uses)), build(&flat, first(if flat.is_empty() { uses } else { &flat }))];
    for region in loops.iter().copied().filter(|&r| outer(r)) {
        let held: Vec<Span> = uses.iter().copied().filter(|&u| inside(u, region)).collect();
        let held_flat: Vec<Span> = held.iter().copied().filter(|&u| !nested(u)).collect();
        for anchor in anchors(clean, region.0) {
            options.push(build(&held_flat, anchor));
            options.push(build(&held, anchor));
        }
    }
    options.into_iter().flatten().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_address_hoist_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
