//! cursor_advance_first.py: a cursor advanced after the reads of its fields, advanced first and read back.
//! `ni`: a step literal Python's `int(text, 0)` rejects (a `u`/`l` suffix is stripped first, a leading zero is not
//! allowed) or one beyond `u128`.
use super::c_scan::{close as c_close, enclosing_block};
use super::integer_repair_support::{address_taken, edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, re_m, slice, Edit};
use super::wave3_m_util::int0;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;
const LIMIT: usize = 6;

fn g(t: &[char]) -> String { t.iter().collect() }
fn strip(t: &[char]) -> &[char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && py_isspace(t[a]) { a += 1; }
    while b > a && py_isspace(t[b - 1]) { b -= 1; }
    &t[a..b]
}
fn rfind_ch(t: &[char], ch: char, lo: usize, hi: usize) -> isize {
    let hi = hi.min(t.len());
    (lo..hi).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_number(text)`: `Err` when Python raises or the value is out of range.
fn number(text: &[char]) -> Result<i128, ()> {
    let t: Text = text.iter().copied().filter(|&c| c != ' ').collect();
    let neg = t.first() == Some(&'-');
    let mut u: &[char] = &t;
    while u.first() == Some(&'-') { u = &u[1..]; }
    while u.last().map_or(false, |c| "uUlL".contains(*c)) { u = &u[..u.len() - 1]; }
    match int0(u) { Ok(Some(v)) if v <= i128::MAX as u128 => Ok(if neg { -(v as i128) } else { v as i128 }), _ => Err(()) }
}

fn items(clean: &[char], lo: usize, hi: usize) -> Option<Vec<(usize, usize)>> {
    let next = re(r"[;{(]");
    let mut out = vec![];
    let (mut start, mut at) = (lo, lo);
    loop {
        let hit = if at <= hi { next.search(&clean[..hi.min(clean.len())], at) } else { None };
        let Some(hit) = hit else {
            return if strip(slice(clean, start, hi)).is_empty() { Some(out) } else { None };
        };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        match clean[hs] {
            '(' => {
                let close = c_close(clean, hs as isize, &['('], &[')'])?;
                if close < 0 || close as usize >= hi { return None; }
                at = close as usize + 1;
            }
            '{' => {
                let close = c_close(clean, hs as isize, &['{'], &['}'])?;
                if close < 0 || close as usize >= hi { return None; }
                at = close as usize + 1;
                if re(r"\s*(?:else\b|while\b)").match_at(slice(clean, at, hi), 0).is_some() { continue; }
                out.push((start, at));
                start = at;
            }
            _ => {
                at = he;
                out.push((start, at));
                start = at;
            }
        }
    }
}

fn run(clean: &[char], its: &[(usize, usize)], p: &str) -> Vec<(usize, usize)> {
    let modifies = re(&format!(r"(?:\b{p}\s*(?:[-+*/|&^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{p}\b)"));
    let label_re = re(&format!(r"\s*(?:case\b[^;{{}}]*?[^:]:(?!:)|default\s*:|(?!default\b){IDENT}\s*:(?!:))"));
    let jump = re(r"\b(?:break|continue|return|goto)\b");
    let mut out: Vec<(usize, usize)> = vec![];
    for &(start, end) in its.iter().rev() {
        let cut = &clean[..end.min(clean.len())];
        let label = if start <= cut.len() { label_re.match_at(cut, start) } else { None };
        let body = label.as_ref().map_or(start, |l| l[1].unwrap());
        let tail = |r: &crate::pyre::Regex, search: bool| if body > cut.len() { None } else if search { r.search(cut, body) } else { r.match_at(cut, body) };
        if tail(&jump, true).is_some() || tail(&label_re, false).is_some() || tail(&modifies, true).is_some() { break; }
        out.insert(0, (body, end));
        if label.is_some() { break; }
    }
    out
}

/// One step match: `start`, `end`, `p` span, amount text.
struct Step { start: usize, end: usize, p: (usize, usize), amount: Text }

fn site(part: &View, step: &Step) -> Result<Option<Vec<Edit>>, ()> {
    let clean = &part.clean;
    let p = clean[step.p.0..step.p.1].to_vec();
    let ps = g(&p);
    let n = number(&step.amount)?;
    let opening = enclosing_block(clean, step.p.0 as isize, part.opening as isize).ok_or(())?;
    if n == 0 || opening < 0 { return Ok(None); }
    let its = items(clean, opening as usize + 1, step.p.0);
    let rn = match &its { Some(i) if !i.is_empty() => run(clean, i, &ps), _ => vec![] };
    if rn.is_empty() { return Ok(None); }
    let (lo, hi) = (rn[0].0, rn.last().unwrap().1);
    let region = slice(clean, lo, hi);
    let uses = finditer(&re(&format!(r"\b{ps}\b")), region, 0, region.len());
    if uses.is_empty() { return Ok(None); }
    let index_re = re(&format!(r"{ps}\s*\[\s*(-?\s*{NUMBER})\s*\]"));
    let deref_re = re(r"(?<![\w)\]\s])\s*\*\s*$|(?:^|[(=,;{}!~&|^+\-<>?:])\s*\*\s*$");
    let after_re = re(&format!(r"{ps}\s*(?:\+\+|--|\[|->|\.)"));
    let mut edits: Vec<Edit> = vec![];
    for u in &uses {
        let at = lo + u[0].unwrap();
        let rest = slice(clean, at, hi);
        let deref = deref_re.search(slice(clean, lo, at), 0).is_some();
        if let Some(ix) = index_re.match_at(rest, 0) {
            let k = number(group(rest, &ix, 1))?;
            edits.push((at, at + ix[1].unwrap(), cs(&format!("{ps}[{}]", k - n))));
        } else if deref && after_re.match_at(rest, 0).is_none() {
            let star = rfind_ch(clean, '*', lo, at);
            edits.push((star as usize, at + p.len(), cs(&format!("{ps}[{}]", -n))));
        } else {
            return Ok(None);
        }
    }
    let lead = clean[lo..hi].iter().take_while(|&&c| py_isspace(c)).count();
    let first = lo + lead;
    let line = (rfind_ch(clean, '\n', 0, first) + 1) as usize;
    let indent: Text = if strip(&clean[line..first]).is_empty() { clean[line..first].to_vec() } else { vec![] };
    let separator = if !indent.is_empty() || line == first { let mut s = cs("\n"); s.extend(&indent); s } else { cs(" ") };
    let mut ins = cs(&format!("{ps} += {};", g(&step.amount)));
    ins.extend(separator);
    edits.push((first, first, ins));
    let step_line = (rfind_ch(clean, '\n', 0, step.p.0) + 1) as usize;
    if strip(&clean[step_line..step.p.0]).is_empty() && clean.get(step.end) == Some(&'\n') {
        edits.push((step_line, step.end + 1, vec![]));
    } else {
        edits.push((step.p.0, step.end, vec![]));
    }
    Ok(Some(edits))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:asm|__asm__)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let step_re = re_m(&format!(
        r"(?:(?<=[;{{}}:])|^)([ \t]*)({IDENT})\s*(?:\+=\s*({NUMBER})|=\s*(?:\2)\s*\+\s*({NUMBER}))\s*;"));
    let mut sites: Vec<Vec<Edit>> = vec![];
    for m in finditer(&step_re, &part.clean, part.opening + 1, part.end) {
        let m: Caps = m;
        let (s, e) = (m[0].unwrap(), m[1].unwrap());
        let p = group(&part.clean, &m, 2).to_vec();
        let pre = &part.clean[..s];
        if re(&format!(r"\*\s*{}\s*[;,=)\[]", g(&p))).search(pre, 0).is_none() || address_taken(part.body(), &p) { continue; }
        let amount = if m[6].is_some() { group(&part.clean, &m, 3).to_vec() } else { group(&part.clean, &m, 4).to_vec() };
        let step = Step { start: s, end: e, p: (m[4].unwrap(), m[5].unwrap()), amount };
        match site(&part, &step) {
            Err(()) => return None,
            Ok(Some(edits)) => sites.push(edits),
            Ok(None) => {}
        }
    }
    let mut results: Vec<(Text, Text)> = vec![];
    let mut choices: Vec<Vec<&Vec<Edit>>> = sites.iter().rev().map(|s| vec![s]).collect();
    if sites.len() > 1 { choices.push(sites.iter().collect()); }
    for chosen in choices {
        let all: Vec<Edit> = chosen.iter().flat_map(|s| s.iter().cloned()).collect();
        let text = edit(source, &all);
        let item = (cs("cursor_advance_first"), text.clone());
        if text != source && !results.contains(&item) { results.push(item); }
        if results.len() >= LIMIT { break; }
    }
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "cursor_advance_first.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
