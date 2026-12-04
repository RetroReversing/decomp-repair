//! zero_guard_u16_counter.py: m2c's guard on a register that is known to be zero, written as the `u16` counter test it came from.
//! `variants(source, name)` is complete; `None` (ni) where Python raises (the guard's source text no longer matches once its
//! comments are back).
use super::csource::{blank, find, sub};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::pyre::{Regex, DOTALL};

type Text = Vec<char>;
const FAMILY: &str = "zero_guard_u16_counter";
const IDENT: &str = r"[A-Za-z_]\w*";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn rx_s(p: &str) -> Regex {
    super::rx(&[&cs(p)], DOTALL)
}
fn cond_re() -> Regex {
    rx_s(&format!(r"^\(?\s*\(u32\)\s*\(\s*({IDENT})\s*&\s*0x[fF]{{4}}\s*\)\s*\)?\s*<\s*(.+)$"))
}
fn guard_re() -> Regex {
    rx_s(&format!(r"^\s*({IDENT})\s*<\s*(.+?)\s*$"))
}

fn norm(t: &[char]) -> Text {
    sub(&re(r"\s+"), t, &[])
}
fn strip_parens(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close(&t, 0, '(', ')') == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}
fn truthy(c: Option<usize>) -> Option<usize> {
    c.filter(|&x| x != 0)
}

#[derive(Clone)]
struct If {
    start: usize,
    c0: usize,
    c1: usize,
    t0: usize,
    t1: usize,
    e0: Option<usize>,
    e1: Option<usize>,
}

fn ifs_of(clean: &[char], lo: usize, hi: usize) -> Vec<If> {
    let mut found = vec![];
    for hit in re(r"\bif\s*\(").find_all(slice(clean, lo, hi)) {
        let start = lo + hit[0].unwrap();
        let paren = lo + hit[1].unwrap() - 1;
        let Some(cond_end) = truthy(close(clean, paren, '(', ')')) else { continue };
        let Some(brace) = re(r"\s*\{").match_at(slice_from(clean, cond_end), 0) else { continue };
        let then_open = cond_end + brace[1].unwrap() - 1;
        let Some(then_end) = truthy(close(clean, then_open, '{', '}')) else { continue };
        let (mut else_start, mut else_end) = (None, None);
        if let Some(tail) = re(r"\s*else\b\s*").match_at(slice_from(clean, then_end), 0) {
            let es = then_end + tail[1].unwrap();
            else_start = Some(es);
            if clean.get(es) == Some(&'{') {
                else_end = close(clean, es, '{', '}');
            } else if let Some(nested) = re(r"if\s*\(").match_at(slice_from(clean, es), 0) {
                let end = close(clean, es + nested[1].unwrap() - 1, '(', ')');
                let body = truthy(end).and_then(|e| re(r"\s*\{").match_at(slice_from(clean, e), 0).map(|b| (e, b)));
                else_end = body.and_then(|(e, b)| close(clean, e + b[1].unwrap() - 1, '{', '}'));
            }
        }
        found.push(If { start, c0: paren + 1, c1: cond_end - 1, t0: then_open, t1: then_end, e0: else_start, e1: else_end });
    }
    found
}

fn is_zero(clean: &[char], ifs: &[If], var: &[char], at: usize) -> bool {
    let v = esc(var);
    let nonzero = re(&format!(r"^\s*(?:\(\s*)*{v}(?:\s*\))*\s*(?:!=\s*0[uUlL]*)?\s*$"));
    let iszero = re(&format!(
        r"(?:\(\s*(?:\(\s*s32\s*\)\s*)?{v}\s*\)|(?<![\w.>]){v})\s*==\s*0\b|!\s*\(?\s*{v}\b"
    ));
    for i in ifs {
        let cond = slice(clean, i.c0, i.c1);
        if let (Some(e0), Some(e1)) = (i.e0, i.e1) {
            if e1 != 0 && e0 <= at && at < e1 && nonzero.match_at(&strip_parens(cond), 0).is_some() {
                return true;
            }
        }
        if i.t0 < at && at < i.t1 && iszero.search(cond, 0).is_some() && !super::pattern_repairs::contains(cond, "||") {
            return true;
        }
    }
    false
}

struct Site {
    count: Text,
    guard: If,
    store: (usize, usize),
    cond: (usize, usize),
}

fn sites_of(source: &[char], name: &[char]) -> Option<(Text, Vec<Site>)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = clean.iter().enumerate().take(span.1.min(clean.len())).skip(span.0).find(|(_, &c)| c == '{').map(|(i, _)| i)?;
    let end = truthy(close(&clean, opening, '{', '}'))?;
    let ifs = ifs_of(&clean, opening, end);
    let mut sites = vec![];
    for hit in finditer(&re(r"\}\s*while\s*\("), &clean, opening, end) {
        let paren = hit[1].unwrap() - 1;
        let Some(cond_end) = truthy(close(&clean, paren, '(', ')')) else { continue };
        if re(r"\s*;").match_at(slice_from(&clean, cond_end), 0).is_none() {
            continue;
        }
        let inner = strip_parens(slice(&clean, paren + 1, cond_end - 1));
        let Some(cond) = cond_re().match_at(&inner, 0) else { continue };
        let count = group(&inner, &cond, 1).to_vec();
        let bound = norm(&strip_parens(group(&inner, &cond, 2)));
        let body_end = hit[0].unwrap();
        let mut body_open = None;
        let mut pos = body_end;
        while pos > opening {
            if clean[pos] == '{' && close(&clean, pos, '{', '}') == Some(body_end + 1) {
                body_open = Some(pos);
                break;
            }
            pos -= 1;
        }
        let Some(body_open) = body_open else { continue };
        if re(r"\bdo\s*$").search(slice(&clean, opening, body_open), 0).is_none() {
            continue;
        }
        let dohay = slice(&clean, opening, body_open);
        let Some(rel) = (0..dohay.len().saturating_sub(1)).rev().find(|&i| dohay[i] == 'd' && dohay[i + 1] == 'o') else { continue };
        let dopos = opening + rel;
        let guards: Vec<&If> = ifs.iter().filter(|g| g.t0 < dopos && dopos < g.t1).collect();
        if guards.is_empty() {
            continue;
        }
        let mut guard = guards[0];
        for g in &guards {
            if g.t0 > guard.t0 {
                guard = g;
            }
        }
        let gtext = strip_parens(slice(&clean, guard.c0, guard.c1));
        let Some(test) = guard_re().match_at(&gtext, 0) else { continue };
        if norm(&strip_parens(group(&gtext, &test, 2))) != bound || group(&gtext, &test, 1) == count.as_slice() {
            continue;
        }
        if !is_zero(&clean, &ifs, group(&gtext, &test, 1), guard.start) {
            continue;
        }
        let region = slice(&clean, opening, dopos);
        let stores = re(&format!(r"(?<![\w.>]){}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)\s*([^;]*);", esc(&count))).find_all(region);
        let Some(last) = stores.last() else { continue };
        let value = st(strip(group(region, last, 1)));
        if !["0", "0U", "0u"].contains(&value.as_str()) {
            continue;
        }
        sites.push(Site { count, guard: guard.clone(), store: (opening + last[0].unwrap(), opening + last[1].unwrap()), cond: (guard.c0, guard.c1) });
    }
    Some((clean, sites))
}

/// `_apply`: `Err` where Python raises (`test` is `None`), `Ok(None)` where it answers `None`.
fn apply(source: &[char], clean: &[char], sites: &[&Site], name: &[char]) -> Result<Option<Text>, ()> {
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut counts: Vec<Text> = vec![];
    for site in sites {
        if !counts.contains(&site.count) {
            counts.push(site.count.clone());
        }
        let guard_start = site.guard.start;
        let (c0, c1) = site.cond;
        let gt = strip_parens(slice(source, c0, c1));
        let test = guard_re().match_at(&gt, 0).ok_or(())?;
        let mut t = site.count.clone();
        t.extend_from_slice(&cs(" < "));
        t.extend_from_slice(strip(group(&gt, &test, 2)));
        edits.push((c0, c1, t));
        let (s0, s1) = site.store;
        if s0 > guard_start {
            let line0 = source[..s0.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let line1 = match source[s1.min(source.len())..].iter().position(|&c| c == '\n') {
                Some(p) => s1 + p + 1,
                None => source.len(),
            };
            if strip(slice(source, line0, s0)).is_empty() && strip(slice(source, s1, line1)).is_empty() {
                edits.push((line0, line1, vec![]));
            } else {
                edits.push((s0, s1, vec![]));
            }
            let g_line = source[..guard_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            let lead = re(r"[ \t]*").match_at(slice_from(source, g_line), 0).unwrap();
            let indent: Text = slice_from(source, g_line)[..lead[1].unwrap()].to_vec();
            if !strip(slice(source, g_line, guard_start)).is_empty() {
                return Ok(None);
            }
            if re(r"\belse\s*$").search(slice(clean, 0, g_line), 0).is_some() {
                let stmt_end = truthy(site.guard.e1).unwrap_or(site.guard.t1);
                let mut open = indent.clone();
                open.extend_from_slice(&cs("{\n"));
                open.extend_from_slice(&indent);
                open.extend_from_slice(&site.count);
                open.extend_from_slice(&cs(" = 0;\n"));
                edits.push((g_line, g_line, open));
                let mut shut = vec!['\n'];
                shut.extend_from_slice(&indent);
                shut.push('}');
                edits.push((stmt_end, stmt_end, shut));
            } else {
                let mut t = indent.clone();
                t.extend_from_slice(&site.count);
                t.extend_from_slice(&cs(" = 0;\n"));
                edits.push((g_line, g_line, t));
            }
        }
    }
    edits.sort_by(|a, b| (b.0, b.1).cmp(&(a.0, a.1)));
    let mut out = source.to_vec();
    for (a, b, text) in edits {
        let mut n = slice(&out, 0, a).to_vec();
        n.extend_from_slice(&text);
        n.extend_from_slice(slice_from(&out, b));
        out = n;
    }
    let Some(span) = find(&out, name) else { return Ok(None) };
    let mut body = slice(&out, span.0, span.1).to_vec();
    for count in &counts {
        let c = esc(count);
        let c4 = r"0x[fF]{4}";
        body = sub(&re(&format!(r"\(\s*\(u32\)\s*\(\s*{c}\s*&\s*{c4}\s*\)\s*\)")), &body, count);
        body = sub(&re(&format!(r"\(u32\)\s*\(\s*{c}\s*&\s*{c4}\s*\)")), &body, count);
        body = sub(&re(&format!(r"\(\s*{c}\s*&\s*{c4}\s*\)")), &body, count);
        body = sub(&re(&format!(r"(?<![\w.>]){c}\s*&\s*{c4}\b")), &body, count);
        let decl = re(&format!(
            r"(?m)^([ \t]*)(?:register\s+)?(?:(?:unsigned|signed)\s+)?(?:char|short|int|long|[su](?:8|16|32))(?:\s+int)?[ \t]+{c}[ \t]*;"
        ));
        let Some(m) = decl.search(&body, 0) else { return Ok(None) };
        let mut n = body[..m[0].unwrap()].to_vec();
        n.extend_from_slice(group(&body, &m, 1));
        n.extend_from_slice(&cs("u16 "));
        n.extend_from_slice(count);
        n.push(';');
        n.extend_from_slice(&body[m[1].unwrap()..]);
        body = n;
    }
    let mut res = slice(&out, 0, span.0).to_vec();
    res.extend_from_slice(&body);
    res.extend_from_slice(slice_from(&out, span.1));
    Ok(Some(res))
}

/// `variants(source, name)`; `None`: keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((clean, sites)) = sites_of(source, name) else { return Some(vec![]) };
    if sites.is_empty() {
        return Some(vec![]);
    }
    let mut groups: Vec<Vec<&Site>> = sites.iter().map(|s| vec![s]).collect();
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for g in groups {
        let child = apply(source, &clean, &g, name).ok()?;
        if let Some(child) = child {
            if !child.is_empty() && !seen.contains(&child) {
                seen.push(child.clone());
                result.push((FAMILY.to_string(), child));
            }
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "zero_guard_u16_counter.variants" => {
            let Some(r) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".to_string()) };
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
