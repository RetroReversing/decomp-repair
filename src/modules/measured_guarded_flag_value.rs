//! measured_guarded_flag_value.py: delay a local flag expression until its guarded use, as the target does.
//! `None` (keep the Python): `mips::normalized_integer_lines` hands over (a non-ASCII hexadecimal digit in a row), or a
//! literal does not fit an `i128`.
use super::integer_repair_support::{edit, integer, py_int, view, IDENT, NUMBER};
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape};

type S = Vec<char>;

fn esc(x: &[char]) -> String { escape(x).iter().collect() }
fn st(x: &[char]) -> String { x.iter().collect() }

/// `variants(source, name, header, rows)`; `rows` are `(marker, target, candidate)` triples.
pub fn variants(source: &[char], name: &[char], header: &[char], rows: &[(S, S, S)]) -> Option<Vec<(S, S)>> {
    if !(20..=45).contains(&rows.len()) {
        return Some(vec![]);
    }
    let lefts: Vec<S> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let rights: Vec<S> = rows.iter().filter(|r| !r.2.is_empty()).map(|r| r.2.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let candidate = normalized_integer_lines(&rights)?.join(&'\n');
    let witness_re = re(
        r"lbu \$v1, -(?P<offset>\d+)\(\$a1\)\naddiu \$v0, \$zero, (?P<test>\d+)\nbeq \$v1, \$v0, [^\n]+\nori \$v1, \$a0, (?P<mask>\d+)\nsw \$v1, \(\$a1\)",
    );
    let Some(w) = witness_re.search(&target, 0) else { return Some(vec![]) };
    let wg = |n: &str| group(&target, &w, witness_re.names[n]).to_vec();
    let (w_off, w_test, w_mask) = (wg("offset"), wg("test"), wg("mask"));
    if re(&format!(r"ori \$a1, \$v0, {}\nlbu \$v1, -{}\(\$a0\)", st(&w_mask), st(&w_off))).search(&candidate, 0).is_none() {
        return Some(vec![]);
    }
    let Some(mut part) = view(source, name) else { return Some(vec![]) };
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return Some(vec![]) };
    if re(r"\b(?:volatile|asm|__asm__|__LINE__)\b").search(&part.clean, 0).is_some() {
        return Some(vec![]);
    }
    part.end = end;
    let body = part.body().to_vec();
    let sre = re(&format!(
        r"(?P<assignment>(?P<dst>{IDENT})\s*=\s*(?P<src>{IDENT})\s*\|\s*(?P<mask>{NUMBER})\s*;)\s*if\s*\(\s*M2C_FIELD\(\s*&(?P<global>{IDENT})\s*,\s*u8\s*\*\s*,\s*-(?P<offset>{NUMBER})\s*\)\s*!=\s*(?P<test>{NUMBER})\s*\)\s*{{"
    ));
    let hits = finditer(&sre, &body, 0, body.len());
    if hits.len() != 1 {
        return Some(vec![]);
    }
    let hit = &hits[0];
    let g = |n: &str| group(&body, hit, sre.names[n]).to_vec();
    let (dst, src, glob) = (g("dst"), g("src"), g("global"));
    if src == dst {
        return Some(vec![]);
    }
    let (m1, m2) = (integer(&g("mask"))?, py_int(&w_mask, 10)?);
    let (o1, o2) = (integer(&g("offset"))?, py_int(&w_off, 10)?);
    let (t1, t2) = (integer(&g("test"))?, py_int(&w_test, 10)?);
    if m1 != m2 || o1 != o2 || t1 != t2 {
        return Some(vec![]);
    }
    let hi = cs(&format!("%hi({})", st(&glob)));
    if !(0..=target.len().saturating_sub(hi.len())).any(|i| target.len() >= hi.len() && target[i..i + hi.len()] == hi[..]) {
        return Some(vec![]);
    }
    let before = slice(&part.clean, 0, part.opening);
    let (d, sr) = (esc(&dst), esc(&src));
    let mut context = source.to_vec();
    context.push('\n');
    context.extend_from_slice(header);
    if re(&format!(r"\bextern\s+M2C_UNK\s+{}\s*;", esc(&glob))).search(before, 0).is_none()
        || !(re(&format!(r"\bs32\s+{sr}\s*;")).search(&body, 0).is_some() && re(&format!(r"\bs32\s+{d}\s*;")).search(&body, 0).is_some())
        || re_m(&format!(r"^\s*#\s*(?:define|undef)\s+(?:{sr}|{d})\b")).search(&context, 0).is_some()
    {
        return Some(vec![]);
    }
    let start = part.opening + 1;
    let brace = start + hit[1].unwrap() - 1;
    let Some(branch_end) = close(&part.clean, brace, '{', '}') else { return Some(vec![]) };
    if re(&format!(r"\b{d}\b")).search(slice(&part.clean, branch_end, part.end), 0).is_some()
        || re(&format!(r"(?&)\s*{d}\b")).search(&body, 0).is_some()
        || re(&format!(r"\b{d}\s*=(?!=)")).find_all(&body).len() != 1
    {
        return Some(vec![]);
    }
    let hs = start + hit[0].unwrap();
    let line = source[..hs.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    if slice(source, line, hs).iter().any(|&c| !crate::scan::py_isspace(c)) {
        return Some(vec![]);
    }
    let original = slice(source, hs, start + hit[1].unwrap());
    let has = |p: &str| { let p = cs(p); original.windows(p.len()).any(|w| w == &p[..]) };
    if has("/*") || has("//") || has("#") {
        return Some(vec![]);
    }
    let (as_, ae) = (start + hit[2 * sre.names["assignment"]].unwrap(), start + hit[2 * sre.names["assignment"] + 1].unwrap());
    let mut moved = cs("\n        ");
    moved.extend(g("assignment"));
    let fixed = edit(source, &[(as_, ae, vec![]), (brace + 1, brace + 1, moved)]);
    Some(vec![(cs("measured_guarded_flag_value"), fixed)])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_guarded_flag_value.variants" => {
            let rows: Vec<(S, S, S)> = items(a[3]).iter().map(|r| { let p = items(r); (text(p[0]), text(p[1]), text(p[2])) }).collect();
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
