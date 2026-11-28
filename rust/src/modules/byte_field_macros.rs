//! byte_field_macros.py: expose simple byte-field accessors (`#define F(base, off) (*(T *)((u8 *)(base) + (off)))`) to the native
//! parser without implementing cpp. The Python's typed-kernel shortcut for the argument scan answers as `_python_arguments`; this
//! port is that.
use super::csource::{blank, splitlines, strip};
use super::{cs, escape, rx};
use crate::pyre::MULTILINE;
use std::collections::HashSet;

type Text = Vec<char>;

const IDENT: &str = r"[A-Za-z_]\w*";

fn join(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `_python_arguments(clean, start)`: cpp separates arguments at parenthesis depth zero, even inside [] or {}.
fn arguments(clean: &[char], start: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let (mut depth, mut first, mut parts) = (0i32, start, vec![]);
    for pos in start..clean.len() {
        match clean[pos] {
            '(' => depth += 1,
            ')' => {
                if depth == 0 {
                    parts.push((first, pos));
                    return if parts.len() == 2 { Some((pos + 1, parts)) } else { None };
                }
                depth -= 1;
            }
            ',' if depth == 0 => {
                parts.push((first, pos));
                first = pos + 1;
            }
            _ => {}
        }
    }
    None
}

/// `expand(source, header='')`: expand visible byte-field lvalues, keeping directives, physical lines and evaluation counts.
pub fn expand(source: &[char], header: &[char]) -> Text {
    if source.len() + header.len() > 2_000_000 {
        return source.to_vec();
    }
    let combined = join(&[header, &cs("\n"), source]);
    let clean = blank(&combined);
    let bad1 = rx(&[&cs(r"\\(?:\r\n?|\n)|\?\?|%:")], 0);
    let bad2 = rx(&[&cs(r"\b(?:__LINE__|__FILE__|__COUNTER__|__BASE_FILE__|__INCLUDE_LEVEL__|__builtin_(?:LINE|COLUMN|FILE|source_location)|_Pragma|__pragma)\b")], 0);
    let directive = rx(&[&cs(r"^[^\S\n]*#[^\S\n]*(\w+)")], MULTILINE);
    if bad1.search(&combined, 0).is_some()
        || bad2.search(&clean, 0).is_some()
        || directive.find_all(&clean).iter().any(|m| clean[m[2].unwrap()..m[3].unwrap()] != cs("define")[..])
    {
        return source.to_vec();
    }
    // Accessors inside stringified/pasted arguments must not be expanded early.
    let defline = rx(&[&cs(r"\s*#\s*define\b")], 0);
    for line in splitlines(&clean) {
        if defline.match_at(line, 0).is_some() {
            let at = line.iter().position(|&c| c == '#').unwrap();
            if line[at + 1..].contains(&'#') {
                return source.to_vec();
            }
        }
    }
    let name_re = rx(&[&cs(&format!(r"^[^\S\n]*#[^\S\n]*define[^\S\n]+({IDENT})\b"))], MULTILINE);
    let names: Vec<Text> = name_re.find_all(&clean).iter().map(|m| clean[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let macro_names: HashSet<Text> = names.iter().cloned().collect();
    let define = rx(&[&cs(&format!(r"^[^\S\n]*#[^\S\n]*define[^\S\n]+({IDENT})\(([^()\n]*)\)[^\S\n]+([^\n]+)"))], MULTILINE);
    let ident = rx(&[&cs(IDENT)], 0);
    let ident_full = rx(&[&cs(&format!(r"(?:{IDENT})\Z"))], 0);
    let ty = format!(r"(?:{IDENT}(?:\s+{IDENT})*)(?:\s*\*)*");
    let body_re = rx(
        &[&cs(&format!(
            r"(?:^\s*\(\s*\*\s*\(\s*(?P<type>{ty})\s*\*\s*\)\s*\(\s*\(\s*(?P<byte>char|s8|u8|unsigned\s+char)\s*\*\s*\)\s*\(\s*BASE\s*\)\s*\+\s*\(\s*OFFSET\s*\)\s*\)\s*\)\s*$)\Z"
        ))],
        0,
    );
    let mut definitions: Vec<(Text, (Text, Text, bool))> = vec![];
    for hit in define.find_all(&clean) {
        let g = |n: usize| clean[hit[2 * n].unwrap()..hit[2 * n + 1].unwrap()].to_vec();
        let (nm, parameters, body) = (g(1), g(2), g(3));
        let args: Vec<Text> = parameters.split(|&c| c == ',').map(|p| strip(p).to_vec()).collect();
        let count = names.iter().filter(|n| **n == nm).count();
        if count != 1 || args.len() != 2 || args[0] == args[1] || !args.iter().all(|a| ident_full.match_at(a, 0).is_some()) {
            continue;
        }
        let params = [(args[0].clone(), cs("BASE")), (args[1].clone(), cs("OFFSET"))];
        let mut normalized: Text = vec![];
        let mut at = 0;
        for m in ident.find_all(&body) {
            normalized.extend_from_slice(&body[at..m[0].unwrap()]);
            let w = &body[m[0].unwrap()..m[1].unwrap()];
            match params.iter().find(|(k, _)| k == w) {
                Some((_, v)) => normalized.extend(v),
                None => normalized.extend_from_slice(w),
            }
            at = m[1].unwrap();
        }
        normalized.extend_from_slice(&body[at..]);
        let Some(field) = body_re.match_at(&normalized, 0) else { continue };
        let f = |n: usize| normalized[field[2 * n].unwrap()..field[2 * n + 1].unwrap()].to_vec();
        let (ftype, fbyte) = (f(1), f(2));
        let joined = join(&[&ftype, &cs(" "), &fbyte]);
        let clash = ident.find_all(&joined).iter().any(|m| {
            let w = joined[m[0].unwrap()..m[1].unwrap()].to_vec();
            macro_names.contains(&w) || w == cs("BASE") || w == cs("OFFSET")
        });
        if clash {
            continue;
        }
        let entry = (strip(&ftype).to_vec(), fbyte, hit[0].unwrap() < header.len() + 1);
        match definitions.iter_mut().find(|(k, _)| *k == nm) {
            Some(e) => e.1 = entry,
            None => definitions.push((nm, entry)),
        }
    }
    if definitions.is_empty() {
        return source.to_vec();
    }
    let mut alt: Text = vec![];
    for (i, (n, _)) in definitions.iter().enumerate() {
        if i > 0 {
            alt.push('|');
        }
        alt.extend(escape(n));
    }
    let calls = rx(&[&cs(r"\b("), &alt, &cs(r")\s*\(")], 0);
    let directive_line = rx(&[&cs(r"^[^\S\n]*#[^\n]*")], MULTILINE);
    let mut source = source.to_vec();
    for _ in 0..512 {
        let mut clean = blank(&source);
        let mut starts: Vec<(Text, usize)> = vec![];
        for hit in define.find_all(&clean) {
            let nm = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            let end = hit[1].unwrap();
            match starts.iter_mut().find(|(k, _)| *k == nm) {
                Some(e) => e.1 = end,
                None => starts.push((nm, end)),
            }
        }
        let mut blanked = vec![];
        let mut at = 0;
        for m in directive_line.find_all(&clean) {
            blanked.extend_from_slice(&clean[at..m[0].unwrap()]);
            blanked.extend(std::iter::repeat(' ').take(m[1].unwrap() - m[0].unwrap()));
            at = m[1].unwrap();
        }
        blanked.extend_from_slice(&clean[at..]);
        clean = blanked;
        let mut changed = false;
        for hit in calls.find_all(&clean).into_iter().rev() {
            let nm = clean[hit[2].unwrap()..hit[3].unwrap()].to_vec();
            let (ctype, byte, in_header) = definitions.iter().find(|(k, _)| *k == nm).unwrap().1.clone();
            let limit = starts.iter().find(|(k, _)| *k == nm).map_or(source.len(), |e| e.1);
            if !in_header && hit[0].unwrap() < limit {
                continue;
            }
            let Some((stop, parts)) = arguments(&clean, hit[1].unwrap()) else { continue };
            let seg = &source[hit[0].unwrap()..stop];
            if seg.contains(&'\n') || seg.contains(&'\r') {
                continue;
            }
            let base = strip(&source[parts[0].0..parts[0].1]).to_vec();
            let offset = strip(&source[parts[1].0..parts[1].1]).to_vec();
            if base.is_empty() || offset.is_empty() {
                continue;
            }
            let plain = join(&[&cs("(*("), &ctype, &cs(" *)(("), &byte, &cs(" *)("), &base, &cs(") + ("), &offset, &cs(")))")]);
            source = join(&[&source[..hit[0].unwrap()], &plain, &source[stop..]]);
            changed = true;
            break;
        }
        if !changed {
            break;
        }
    }
    source
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "byte_field_macros.expand" => Some(s(&expand(&text(a[0]), &text(a[1])))),
        _ => None,
    }
}
