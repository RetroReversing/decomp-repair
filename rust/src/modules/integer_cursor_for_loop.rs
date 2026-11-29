//! integer_cursor_for_loop.py: m2c's hand-reduced copy loop (guard, integer cursors, a bound local) written back as the
//! indexed `for` loop. `variants` answers `None` (ni) where Python raises (the step literals of `stepped_induction_index`).
use super::counted_loop_shapes;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::loop_invariance::{cast_re, declared, runs_each_time, stable};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, lstrip, slice};
use super::stepped_induction_index::{self as sii, assigns, counter_proven, loops, plan, start_proven};
use super::csource::sub;
use super::{cs, escape};

type Text = Vec<char>;
const FAMILY: &str = "integer_cursor_for_loop";
const BOUND_LOCAL: &str = "integer_cursor_for_loop_bound_local";

fn strip_(t: &[char]) -> &[char] { lstrip(rstrip(t)) }
fn s(t: &[char]) -> String { t.iter().collect() }

/// `_starts_stable(part)`; `Err` where Python's loop generator raises.
fn starts_stable(part: &View) -> Result<bool, ()> {
    let clean = &part.clean;
    for lp in loops(part) {
        let lp = lp?;
        let before = slice(clean, part.opening + 1, lp.opening);
        for (counter, k) in lp.strides.iter().filter(|(_, k)| *k == 1) {
            let _ = k;
            let zero = assigns(before, counter);
            match zero.last() { Some(z) if matches!(s(strip_(&z.init)).as_str(), "0" | "0U") => {} _ => continue }
            let chosen: Vec<&Text> = lp.strides.iter().filter(|(v, stride)| v != counter && plan(part, &lp, counter, v, *stride).is_some()).map(|(v, _)| v).collect();
            if chosen.is_empty() { continue; }
            if !counter_proven(part, &lp, counter) { return Ok(false); }
            return Ok(chosen.iter().all(|v| start_proven(part, &lp, v)));
        }
    }
    Ok(false)
}

fn word_regex() -> crate::pyre::Regex {
    re(&format!(r"(?<![\w.])(?<!->)\b({IDENT})\b(\s*[(\[.]|\s*->)?"))
}

fn inline_bound(source: &[char], name: &[char]) -> Option<Text> {
    let part = view(source, name)?;
    let clean = &part.clean;
    let for_re = re(&format!(r"\bfor\s*\(\s*({IDENT}) = 0; \1 < ({IDENT});"));
    for lp in finditer(&for_re, clean, part.opening, part.end) {
        let n = group(clean, &lp, 2).to_vec();
        let ns = s(&n);
        let kind = declared(&part, &n);
        let body = slice(clean, part.opening + 1, part.end - 1);
        let offset = part.opening + 1;
        let copies = finditer(&re_m(&format!(r"^[ \t]*{ns} = {ns};[ \t]*\n")), body, 0, body.len());
        let mut sets = vec![];
        for m in finditer(&re_m(&format!(r"^[ \t]*{ns} = ([^;{{}}=]+);[ \t]*\n")), body, 0, body.len()) {
            if strip_(group(body, &m, 1)) != &n[..] { sets.push(m); }
        }
        let Some(kind) = kind else { continue };
        if kind.is_empty() || sets.len() != 1 || offset + sets[0][1].unwrap() > lp[0].unwrap() { continue; }
        if !runs_each_time(slice(body, 0, lp[0].unwrap() - offset), (sets[0][0].unwrap(), sets[0][1].unwrap())) { continue; }
        let declaration = re_m(&format!(r"^[ \t]*{}\s*\b{ns}\s*;", s(&escape(&kind)))).search(body, 0);
        let mut known: Vec<(usize, usize)> = copies.iter().chain(sets.iter()).map(|m| (m[0].unwrap(), m[1].unwrap())).collect();
        if let Some(d) = &declaration { known.push((d[0].unwrap(), d[1].unwrap())); }
        known.push((lp[4].unwrap() - offset, lp[5].unwrap() - offset));
        let uses = finditer(&re(&format!(r"\b{ns}\b")), body, 0, body.len());
        if uses.iter().any(|u| !known.iter().any(|&(a, b)| a <= u[0].unwrap() && u[0].unwrap() < b)) { continue; }
        let value = strip_(group(body, &sets[0], 1)).to_vec();
        let Some(opening) = (lp[0].unwrap()..clean.len()).find(|&i| clean[i] == '(') else { continue };
        let header_end = close(clean, opening, '(', ')');
        let brace = header_end.and_then(|h| (h..clean.len()).find(|&i| clean[i] == '{'));
        let loop_end = brace.and_then(|b| close(clean, b, '{', '}'));
        let Some(loop_end) = loop_end else { continue };
        if loop_end == 0 || !stable(&part, &value, slice(clean, offset + sets[0][1].unwrap(), loop_end)) { continue; }
        let stripped = sub(&cast_re(), &value, &cs(" "));
        let words: Vec<Text> = word_regex().find_all(&stripped).iter().map(|m| group(&stripped, m, 1).to_vec()).collect();
        let text = if words.iter().all(|w| declared(&part, w).as_ref() == Some(&kind)) {
            format!("({})", s(&value))
        } else {
            format!("({})({})", s(&kind), s(&value))
        };
        let mut edits: Vec<(usize, usize, Text)> = copies.iter().chain(sets.iter()).map(|m| (offset + m[0].unwrap(), offset + m[1].unwrap(), vec![])).collect();
        edits.push((lp[4].unwrap(), lp[5].unwrap(), cs(&text)));
        return Some(edit(source, &edits));
    }
    None
}

/// `variants(source, name)`; `None` when Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some() || !starts_stable(&part).ok()? { return Some(vec![]); }
    let indexed = sii::variants(source, name)?;
    let Some(first) = indexed.first() else { return Some(vec![]) };
    let text = first.1.clone();
    for (family, child) in counted_loop_shapes::variants(&text, name)? {
        if family != "counted_for_loop" { continue; }
        let child = sub(&re_m(r"\n[ \t]*\n(?=for \()"), &child, &cs("\n"));
        let inlined = inline_bound(&child, name);
        let mut out = vec![];
        if let Some(i) = inlined { if !i.is_empty() { out.push((FAMILY.to_string(), i)); } }
        out.push((BOUND_LOCAL.to_string(), child));
        return Some(out);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "integer_cursor_for_loop.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&cs(f)), super::fmt::s(t)]))))
        }
        _ => None,
    }
}
