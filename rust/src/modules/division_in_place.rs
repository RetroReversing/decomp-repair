//! division_in_place.py: m2c's sign-bias block for a signed division whose quotient goes to a new local, written back as one
//! division that the dividend's own variable keeps (`V = E / 2^k;`).
//! `ni` when a literal is a decimal with a leading zero (Python's `int(x, 0)` raises).
use super::integer_repair_support::{edit, locals_for, refs, view, View, Decl, IDENT, NUMBER};
use super::pattern_repairs::{close, finditer, re, slice};
use super::wave3_m_util::{fullmatch, grp, int0, strip};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "division_in_place";
const LIMIT: usize = 4;

fn st(t: &[char]) -> String { t.iter().collect() }

/// `_number(text)`: `int(text.rstrip('uUlL'), 0)`; `Err`: raises, `Ok(None)`: beyond 128 bits.
fn number(text: &[char]) -> Result<Option<u128>, ()> {
    let mut end = text.len();
    while end > 0 && "uUlL".contains(text[end - 1]) { end -= 1; }
    int0(&text[..end])
}

/// `_unit(expr)`.
fn unit(expr: &[char]) -> Text {
    let expr = strip(expr);
    if fullmatch(&[&cs(IDENT)], 0, expr).is_some() { return expr.to_vec(); }
    if expr.first() == Some(&'(') && close(expr, 0, '(', ')') == Some(expr.len()) { return expr.to_vec(); }
    let mut out = vec!['('];
    out.extend_from_slice(expr);
    out.push(')');
    out
}

struct Site { s: usize, e: usize, v: Text, q: Text, expr: (usize, usize), k: u32, q_decl: Decl, later: Vec<(usize, usize)>, alive: bool }

fn sites(part: &View) -> Result<Vec<Site>, ()> {
    let mut signed: Vec<(Text, Decl)> = vec![];
    for d in locals_for(part) {
        let ty = d.type_(part);
        if fullmatch(&[&cs(r"(?:signed\s+)?(?:short|int)|s(?:16|32)")], 0, ty).is_some() {
            let n = d.name(part).to_vec();
            match signed.iter_mut().find(|(k, _)| *k == n) { Some(slot) => slot.1 = d, None => signed.push((n, d)) }
        }
    }
    let template = r"(?<![\w.>])(?P<v>@I@)\s*=\s*(?P<e>[^;{}]+?)\s*;\s*if\s*\(\s*(?P=v)\s*<\s*0\s*\)\s*(?:\{\s*(?P=v)\s*\+=\s*(?P<c1>@N@)\s*;\s*\}|(?P=v)\s*\+=\s*(?P<c2>@N@)\s*;)\s*(?P<q>@I@)\s*=\s*(?:\(\s*s32\s*\)\s*)?(?P=v)\s*>>\s*(?P<k>@N@)\s*;";
    let site = re(&template.replace("@I@", IDENT).replace("@N@", NUMBER));
    let tail = re(r"[;{}]\s*$");
    let clean = &part.clean;
    let mut found = vec![];
    for hit in finditer(&site, clean, part.opening + 1, part.end) {
        let v = grp(clean, &hit, 1).unwrap().to_vec();
        let q = grp(clean, &hit, 5).unwrap().to_vec();
        let (Some(vd), Some(qd)) = (signed.iter().find(|(k, _)| *k == v), signed.iter().find(|(k, _)| *k == q)) else { continue };
        if v == q { continue; }
        if tail.search(slice(clean, part.opening, hit[0].unwrap()), 0).is_none() { continue; }
        let expr = grp(clean, &hit, 2).unwrap();
        if re(r"(?<![<>=!])=(?!=)|\+\+|--|\?|,").search(expr, 0).is_some()
            || re(&format!(r"\b{}\b", st(&escape(&q)))).search(expr, 0).is_some() { continue; }
        let k = number(grp(clean, &hit, 6).unwrap())?;
        let k = match k { Some(k) if (1..=30).contains(&k) => k as u32, _ => continue };
        let c = grp(clean, &hit, 3).or_else(|| grp(clean, &hit, 4)).unwrap();
        if number(c)? != Some((1u128 << k) - 1) { continue; }
        let hend = hit[1].unwrap();
        let alive = refs(part, &vd.1).iter().any(|u| u.0 >= hend);
        let q_uses = refs(part, &qd.1);
        if q_uses.iter().any(|u| u.0 < hit[10].unwrap()) { continue; }
        let later: Vec<(usize, usize)> = q_uses.into_iter().filter(|u| u.0 >= hend).collect();
        found.push(Site { s: hit[0].unwrap(), e: hend, v, q, expr: (hit[4].unwrap(), hit[5].unwrap()), k, q_decl: qd.1.clone(), later, alive });
        if found.len() == LIMIT { break; }
    }
    Ok(found)
}

/// `_declaration(part, decl)`.
fn declaration(part: &View, decl: &Decl) -> (usize, usize) {
    let clean = &part.clean;
    let start = (0..decl.start).rev().find(|&i| clean[i] == '\n').map_or(0, |i| i + 1);
    let end: isize = (decl.end..clean.len()).find(|&i| clean[i] == '\n').map_or(-1, |i| i as isize);
    let stop = if end < 0 { clean.len().saturating_sub(1) } else { end as usize };
    let line = slice(clean, start, stop);
    if strip(line) != strip(&clean[decl.start..decl.end]) {
        return (decl.start, decl.end);
    }
    (start, (end + 1) as usize)
}

/// `variants(source, name)`; `None`: Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if strip(part.body()).is_empty() { return Some(vec![]); }
    let mut out: Vec<Text> = vec![];
    for site in sites(&part).ok()? {
        let power = if (1u64 << site.k) > 0x10 { format!("0x{:X}", 1u64 << site.k) } else { (1u64 << site.k).to_string() };
        let mut quotient = unit(&source[site.expr.0..site.expr.1]);
        quotient.extend(format!(" / {power}").chars());
        let line = |lhs: &Text| -> Text { let mut t = lhs.clone(); t.extend(" = ".chars()); t.extend_from_slice(&quotient); t.push(';'); t };
        if !site.alive {
            let mut in_place = vec![(site.s, site.e, line(&site.v))];
            in_place.extend(site.later.iter().map(|u| (u.0, u.1, site.v.clone())));
            let (a, b) = declaration(&part, &site.q_decl);
            in_place.push((a, b, vec![]));
            let child = edit(source, &in_place);
            if !out.contains(&child) { out.push(child); }
        }
        let child = edit(source, &[(site.s, site.e, line(&site.q))]);
        if !out.contains(&child) { out.push(child); }
    }
    Some(out.into_iter().filter(|c| c != source).map(|c| (cs(FAMILY), c)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "division_in_place.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
