//! remainder_in_place.py: m2c's sign-bias block for a signed remainder by a power of two, written back as `%`.
//! `variants` returns `None` ("keep the Python") when Python would raise or overflow: a number such as `010` that
//! `int(x, 0)` rejects, one over 127 bits, or a declaration/statement on the last line of the source.
use super::integer_repair_support::{edit, locals_for, refs, view, Decl, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, re, rstrip, slice, span, Edit};
use super::wave3_m_util::int0;
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "remainder_in_place";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn esc(t: &[char]) -> String {
    st(&escape(t))
}
fn blank(t: &[char]) -> bool {
    t.iter().all(|&c| py_isspace(c))
}

/// `_number(text)`: `None` when Python raises or the value does not fit.
fn number(text: &[char]) -> Option<i128> {
    let mut t = text;
    while let Some(&c) = t.last() {
        if "uUlL".contains(c) {
            t = &t[..t.len() - 1];
        } else {
            break;
        }
    }
    i128::try_from(int0(t).ok()??).ok()
}

fn find_nl(t: &[char], from: usize) -> Option<usize> {
    t.get(from..)?.iter().position(|&c| c == '\n').map(|p| p + from)
}
fn rfind_nl(t: &[char], end: usize) -> usize {
    t[..end].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1)
}

/// `_statement(part, start, end)`.
fn statement(part: &View, start: usize, end: usize) -> Option<(usize, usize)> {
    let c = &part.clean;
    let line_start = rfind_nl(c, start);
    let line_end = find_nl(c, end)?;
    if !blank(&c[line_start..start]) || !blank(&c[end..line_end]) {
        return Some((start, end));
    }
    Some((line_start, line_end + 1))
}

/// `_assignments(part, decl)`: `Some(None)` is Python's `None` (an assignment inside an expression).
fn assignments(part: &View, decl: &Decl) -> Option<Vec<(usize, usize, Text)>> {
    let pattern = re(&format!(r"(?<![\w.>=!<]){}\s*=(?!=)\s*([^;{{}}]*?)\s*;", esc(decl.name(part))));
    let mut found = vec![];
    for hit in finditer(&pattern, &part.clean, part.opening + 1, part.end) {
        let (s, e) = (hit[0].unwrap(), hit[1].unwrap());
        if decl.start <= s && s < decl.end {
            continue;
        }
        if re(r"[;{}]\s*$").search(slice(&part.clean, part.opening, s), 0).is_none() {
            return None;
        }
        found.push((s, e, group(&part.clean, &hit, 1).to_vec()));
    }
    Some(found)
}

/// `_carrier`: `Ok(None)` is Python's `None`; `Err(())` keeps the Python.
fn carrier(part: &View, t_decl: &Decl, x: &[char]) -> Result<Option<i128>, ()> {
    let found = match assignments(part, t_decl) {
        Some(f) if !f.is_empty() => f,
        _ => return Ok(None),
    };
    let pat = re(&format!(r"{}\s*\+\s*({NUMBER})\Z", esc(x)));
    let mut addends: Vec<i128> = vec![];
    for (_, _, rhs) in &found {
        let Some(hit) = pat.match_at(rhs, 0) else { return Ok(None) };
        let v = number(group(rhs, &hit, 1)).ok_or(())?;
        if !addends.contains(&v) {
            addends.push(v);
        }
    }
    Ok(if addends.len() == 1 { addends.pop() } else { None })
}

/// `_followed`.
fn followed(part: &View, x_decl: &Decl, t_name: &[char], x: &[char]) -> bool {
    let Some(found) = assignments(part, x_decl) else { return false };
    let follow = re(&format!(r"\s*{}\s*=\s*{}\s*\+\s*{NUMBER}\s*;", esc(t_name), esc(x)));
    found.iter().all(|&(_, end, _)| follow.match_at(&part.clean, end).is_some())
}

/// `_declaration(part, decl)`.
fn declaration(part: &View, decl: &Decl) -> Option<(usize, usize)> {
    let c = &part.clean;
    let start = rfind_nl(c, decl.start);
    let end = find_nl(c, decl.end)?;
    let strip = |t: &[char]| -> Text {
        let mut a = 0;
        let mut b = t.len();
        while a < b && py_isspace(t[a]) {
            a += 1;
        }
        while b > a && py_isspace(t[b - 1]) {
            b -= 1;
        }
        t[a..b].to_vec()
    };
    if strip(&c[start..end]) != strip(&c[decl.start..decl.end]) {
        return Some((decl.start, decl.end));
    }
    Some((start, end + 1))
}

fn site() -> Regex {
    let cast = r"(?:\(\s*s32\s*\)\s*)?";
    rx(
        &[&cs(&format!(
            r"(?<![\w.>])(?P<b>{IDENT})\s*=\s*(?P<t>{IDENT})\s*;\s*if\s*\(\s*(?P=t)\s*<\s*0\s*\)\s*(?P<open>\{{)?\s*(?P=b)\s*=\s*(?P<x>{IDENT})\s*\+\s*(?P<c>{NUMBER})\s*;\s*(?(open)\}}\s*)(?P<r>{IDENT})\s*=\s*(?P=t)\s*-\s*\(?\s*{cast}\(\s*{cast}(?P=b)\s*>>\s*(?P<k>{NUMBER})\s*\)\s*(?:\*\s*(?P<n>{NUMBER})|<<\s*(?P<k2>{NUMBER}))\s*\)?\s*;"
        ))],
        0,
    )
}

fn variants_impl(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if blank(part.body()) {
        return Ok(vec![]);
    }
    let signed_re = re(r"(?:(?:signed\s+)?(?:short|int)|s(?:16|32))\Z");
    let signed: Vec<(Text, Decl)> = locals_for(&part)
        .into_iter()
        .filter(|d| signed_re.match_at(d.type_(&part), 0).is_some())
        .map(|d| (d.name(&part).to_vec(), d))
        .collect();
    let get = |n: &[char]| signed.iter().find(|(k, _)| k == n).map(|(_, d)| d);
    let clean = &part.clean;
    let mut out: Vec<Text> = vec![];
    let mut seen = 0;
    let site_re = site();
    let ws = |t: &[char], n: &[char]| t == n;
    let _ = ws;
    for hit in finditer(&site_re, clean, part.opening + 1, part.end) {
        let g = |k: usize| -> Option<&[char]> { hit.get(2 * k).copied().flatten().map(|s| &clean[s..hit[2 * k + 1].unwrap()]) };
        // groups: 1=b 2=t 3=open 4=x 5=c 6=r 7=k 8=n 9=k2
        let (b, t, x, r) = (g(1).unwrap(), g(2).unwrap(), g(4).unwrap(), g(6).unwrap());
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let (Some(bd), Some(td), Some(rd)) = (get(b), get(t), get(r)) else { continue };
        if b == t || b == r || t == r {
            continue;
        }
        if re(r"[;{}]\s*$").search(slice(clean, part.opening, hs), 0).is_none() {
            continue;
        }
        let k = number(g(7).unwrap()).ok_or(())?;
        if !(1..=30).contains(&k) {
            continue;
        }
        if let Some(n) = g(8) {
            if number(n).ok_or(())? != 1i128 << k {
                continue;
            }
        }
        if let Some(k2) = g(9) {
            if number(k2).ok_or(())? != k {
                continue;
            }
        }
        let bias = number(g(5).unwrap()).ok_or(())?;
        let mut addend: Option<i128> = None;
        if x == t {
            if bias != (1i128 << k) - 1 {
                continue;
            }
        } else {
            let Some(xd) = get(x) else { continue };
            addend = carrier(&part, td, x)?;
            match addend {
                None => continue,
                Some(a) => {
                    if bias - a != (1i128 << k) - 1 {
                        continue;
                    }
                }
            }
            if !followed(&part, xd, t, x) {
                continue;
            }
        }
        if refs(&part, bd).iter().any(|&(s, _)| !(hs <= s && s < he)) {
            continue;
        }
        let power = if (1i128 << k) > 0x10 { format!("0x{:X}", 1i128 << k) } else { (1i128 << k).to_string() };
        let (ds, de) = declaration(&part, bd).ok_or(())?;
        let removed: Vec<Edit> = vec![(ds, de, vec![])];
        let rs = hit[2 * 6].unwrap();
        let (stmt_start, _) = statement(&part, hs, rs).ok_or(())?;
        let indent = &clean[rfind_nl(clean, rs)..rs];
        let (rn, tn) = (st(r), st(t));
        let mut plain = {
            let mut e = removed.clone();
            e.push((hs, he, cs(&format!("{rn} = {tn} % {power};"))));
            edit(source, &e)
        };
        if stmt_start != hs {
            let mut e = removed.clone();
            e.push((stmt_start, he, cs(&format!("{}{rn} = {tn} % {power};", st(indent)))));
            plain = edit(source, &e);
        }
        out.push(plain);
        if let (Some(_), true) = (addend, r == x) {
            let t_uses = refs(&part, td);
            let assigned = assignments(&part, td).ok_or(())?;
            let inside = t_uses.iter().filter(|&&(s, _)| hs <= s && s < he).count();
            let own = t_uses.iter().filter(|&&(s, _)| assigned.iter().any(|&(a, e, _)| a <= s && s < e)).count();
            if inside + own == t_uses.len() {
                let am = re(&format!(r"\+\s*({NUMBER})")).search(&assigned[0].2, 0).ok_or(())?;
                let a_text = st(group(&assigned[0].2, &am, 1));
                let xn = st(x);
                let text = if stmt_start != hs {
                    format!("{}{xn} = ({xn} + {a_text}) % {power};", st(indent))
                } else {
                    format!("{xn} = ({xn} + {a_text}) % {power};")
                };
                let mut changes = removed.clone();
                changes.push((stmt_start, he, cs(&text)));
                for &(s, e, _) in &assigned {
                    let (a, b2) = statement(&part, s, e).ok_or(())?;
                    changes.push((a, b2, vec![]));
                }
                let (a, b2) = declaration(&part, td).ok_or(())?;
                changes.push((a, b2, vec![]));
                out.push(edit(source, &changes));
            }
        }
        seen += 1;
        if seen == LIMIT {
            break;
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in out {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    let _ = (span, rstrip);
    Ok(uniq.into_iter().filter(|c| c != source).map(|c| (FAMILY.to_string(), c)).collect())
}

/// `variants(source, name)`: `None` to keep the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    variants_impl(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "remainder_in_place.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
