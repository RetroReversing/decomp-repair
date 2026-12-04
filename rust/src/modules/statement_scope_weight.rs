//! statement_scope_weight.py: one statement of a loop body wrapped in one-shot scopes, a weight for the index it shares.
use super::csource::strip;
use super::integer_repair_support::{edit, view, IDENT};
use super::local_weight_ladder::units;
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from};
use super::{cs, fmt};
use crate::scan::{py_isalnum, py_isspace};

const FAMILY: &str = "statement_scope_weight";
const LIMIT: usize = 40;
const IF_DEPTHS: [usize; 3] = [1, 2, 3];
const STORE_DEPTHS: [usize; 3] = [2, 3, 1];
const LOOP: &str = r"\b(?:for|while)\s*\(|\bdo\s*\{";

type Text = Vec<char>;

fn is_word(c: char) -> bool {
    py_isalnum(c) || c == '_'
}

/// Python's `close(clean, start, left, right)` used for its truthiness only: `None` stands for `None` and for `0`
/// (what a negative `start`, from a failed `find`, gives when the last character is no bracket).
fn pclose(t: &[char], start: isize, l: char, r: char) -> Result<Option<usize>, ()> {
    if start >= 0 {
        return Ok(close(t, start as usize, l, r).filter(|&e| e != 0));
    }
    let last = *t.last().ok_or(())?;
    if start != -1 {
        return Err(());
    }
    if last != l && last != r {
        return Ok(None);
    }
    let mut depth = 0;
    for (i, &c) in t.iter().enumerate() {
        if c == l {
            depth += 1;
        } else if c == r {
            depth -= 1;
        } else {
            continue;
        }
        if depth == 0 {
            return Ok(Some(i + 1));
        }
    }
    Ok(None)
}

fn find_from(t: &[char], c: char, from: usize) -> isize {
    t.iter().skip(from).position(|&x| x == c).map(|p| (p + from) as isize).unwrap_or(-1)
}

fn paren_end(t: &[char], at: isize) -> Result<Option<usize>, ()> {
    pclose(t, at, '(', ')')
}

pub fn statement_end(clean: &[char], mut at: usize, stop: usize) -> Result<Option<usize>, ()> {
    while at < stop && py_isspace(clean[at]) {
        at += 1;
    }
    let region = slice(clean, at, stop);
    if clean[at..].starts_with(&['i', 'f']) && !clean.get(at + 2).is_some_and(|&c| is_word(c)) {
        let paren = find_from(clean, '(', at);
        let Some(end) = paren_end(clean, paren)? else { return Ok(None) };
        let Some(end) = statement_end(clean, end, stop)? else { return Ok(None) };
        if let Some(rest) = re(r"\s*else\b").match_at(slice(clean, end, stop), 0) {
            return statement_end(clean, end + rest[1].unwrap(), stop);
        }
        return Ok(Some(end));
    }
    if re(r"(for|while|switch)\b").match_at(region, 0).is_some() {
        let paren = find_from(clean, '(', at);
        let end = if paren >= 0 { paren_end(clean, paren)? } else { None };
        return match end {
            Some(e) => statement_end(clean, e, stop),
            None => Ok(None),
        };
    }
    if re(r"do\b").match_at(region, 0).is_some() {
        let end = statement_end(clean, at + 2, stop)?;
        let tail = match end {
            Some(e) => re(r"\s*while\s*\(").match_at(slice(clean, e, stop), 0),
            None => None,
        };
        let (Some(e), Some(tail)) = (end, tail) else { return Ok(None) };
        let Some(end) = paren_end(clean, (e + tail[1].unwrap() - 1) as isize)? else { return Ok(None) };
        let semi = find_from(clean, ';', end);
        return Ok(if semi >= 0 { Some(semi as usize + 1) } else { None });
    }
    if *clean.get(at).ok_or(())? == '{' {
        return pclose(clean, at as isize, '{', '}');
    }
    let (mut depth, mut i) = (0i32, at);
    while i < stop {
        depth += "([".contains(clean[i]) as i32 - ")]".contains(clean[i]) as i32;
        if clean[i] == ';' && depth == 0 {
            return Ok(Some(i + 1));
        }
        if clean[i] == '{' || clean[i] == '}' {
            return Ok(None);
        }
        i += 1;
    }
    Ok(None)
}

fn blank_regions(text: &[char], opener: &str) -> Result<Text, ()> {
    let mut out = text.to_vec();
    for hit in finditer(&re(opener), text, 0, text.len()) {
        let at = hit[1].unwrap() - 1;
        let end = if text[at] == '{' {
            pclose(text, at as isize, '{', '}')?
        } else {
            let paren = paren_end(text, at as isize)?;
            let nxt = match paren {
                Some(p) => find_from(text, '{', p),
                None => -1,
            };
            if nxt >= 0 && strip(slice(text, paren.unwrap(), nxt as usize)).is_empty() {
                pclose(text, nxt, '{', '}')?
            } else {
                None
            }
        };
        if let Some(end) = end {
            let s = hit[0].unwrap();
            if end > s {
                for c in out[s..end.min(text.len())].iter_mut() {
                    *c = ' ';
                }
            }
        }
    }
    Ok(out)
}

pub fn breaks_out(text: &[char]) -> Result<bool, ()> {
    let loops = blank_regions(text, LOOP)?;
    let flat = blank_regions(&loops, r"\bswitch\s*\(")?;
    if re(r"\bcontinue\b").search(&loops, 0).is_some() || re(r"\bbreak\b").search(&flat, 0).is_some() {
        return Ok(true);
    }
    let sw = blank_regions(text, r"\bswitch\s*\(")?;
    Ok(re(&format!(r"\bcase\b|\bdefault\s*:|\b(?!default\b){IDENT}\s*:(?!:)")).search(&sw, 0).is_some())
}

/// `statements(source, name)`: `(kind, start, end)`; `Err` where the Python raises.
pub fn statements(source: &[char], name: &[char]) -> Result<Vec<(&'static str, usize, usize)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    let clean = &part.clean;
    let tracked = units(source, name).1;
    let mut out = vec![];
    let store = re(&format!(r"{IDENT}\s*\[[^\];]*\]\s*(?:[-+*/&|^]|<<|>>)?=(?!=)"));
    let ident = re(IDENT);
    for lp in finditer(&re(LOOP), clean, part.opening, part.end) {
        let opening;
        if clean[lp[0].unwrap()] == 'd' {
            opening = lp[1].unwrap() - 1;
        } else {
            let Some(paren) = paren_end(clean, lp[1].unwrap() as isize - 1)? else { continue };
            let Some(nxt) = re(r"\s*\{").match_at(slice_from(clean, paren), 0) else { continue };
            opening = paren + nxt[1].unwrap() - 1;
        }
        let Some(stop) = pclose(clean, opening as isize, '{', '}')? else { continue };
        let mut at = opening + 1;
        while at < stop {
            while at < stop && py_isspace(clean[at]) {
                at += 1;
            }
            if at >= stop {
                break;
            }
            let Some(end) = statement_end(clean, at, stop - 1)? else { break };
            let text = slice(clean, at, end);
            let kind = if text.starts_with(&['i', 'f']) && !text.get(2).is_some_and(|&c| is_word(c)) {
                Some("if")
            } else if store.match_at(text, 0).is_some() && rstrip(text).last() == Some(&';') && {
                let head: &[char] = &text[..text.iter().position(|&c| c == '=').unwrap_or(text.len())];
                ident.find_all(head).iter().skip(1).any(|c| tracked.contains(&head[c[0].unwrap()..c[1].unwrap()]))
            } {
                Some("store")
            } else {
                None
            };
            if let Some(k) = kind {
                if !breaks_out(text)? && !super::pattern_repairs::lstrip(text).starts_with(&['d', 'o']) {
                    out.push((k, at, end));
                }
            }
            at = end;
            let _ = group;
        }
    }
    Ok(out)
}

/// `variants(source, name)`: `(family, text)` pairs.
pub fn variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let found = statements(source, name)?;
    let mut result: Vec<(String, Text)> = vec![];
    if found.is_empty() {
        return Ok(result);
    }
    for kind in ["if", "store"] {
        for &(_, start, end) in found.iter().filter(|f| f.0 == kind) {
            for &depth in if kind == "if" { &IF_DEPTHS } else { &STORE_DEPTHS } {
                let mut rep = cs(&"do { ".repeat(depth));
                rep.extend_from_slice(&source[start..end]);
                rep.extend(cs(&" } while (0);".repeat(depth)));
                result.push((FAMILY.into(), edit(source, &[(start, end, rep)])));
            }
        }
    }
    result.truncate(LIMIT);
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use fmt::*;
    match name {
        "statement_scope_weight.variants" => {
            let Ok(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        n if n.starts_with("statement_scope_weight.") => Some("ni".into()),
        _ => None,
    }
}
