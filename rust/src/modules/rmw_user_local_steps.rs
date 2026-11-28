//! rmw_user_local_steps.py: a word read-modify-write written as one expression, written as a local updated by separate statements.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;

const FAMILY: &str = "rmw_user_local_steps";
const LIMIT: usize = 72;
const IDS: &str = r"[A-Za-z_]\w*";
const FIELD: &str = r"\(\(Field_[A-Za-z_]\w*\s*\*\)\s*\(\(\(char\s*\*\)\s*[A-Za-z_]\w*\)\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\)\)\s*->\s*v";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*";
const CNUM: &str = r"(?:~\s*\(?\s*|-\s*)?(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*\)?";

/// A statement `build` rewrites: where it is and the pieces `_rows` reads (`found[...]` of the Python).
#[derive(Clone)]
struct Hit {
    start: usize,
    end: usize,
    indent: Vec<char>,
    lhs: Vec<char>,
    ty: Vec<char>,
    /// `_steps(found)[0]`: the `a` or `b` group.
    field: Vec<char>,
    steps: Vec<(Vec<char>, Vec<char>)>,
}

fn norm(t: &[char]) -> Vec<char> { t.iter().copied().filter(|&c| !py_isspace(c)).collect() }
fn clamp(t: &[char], i: usize) -> usize { i.min(t.len()) }
fn word_re(w: &str) -> Regex { rx(&[&cs(w)], 0) }

fn stmt_hits(clean: &[char], lo: usize, hi: usize) -> Vec<Hit> {
    let pat = format!(
        r"(?m)^(?P<indent>[ \t]*)(?P<lhs>\(\(Field_(?P<type>{IDS})\s*\*\)\s*\(\(\(char\s*\*\)\s*{IDS}\)\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\)\)\s*->\s*v)\s*=\s*(?:\(\s*{IDS}\s*\)\s*)?\(*\s*(?:\(\s*(?P<a>{FIELD})\s*(?P<op1>[&|])\s*(?P<n1>{NUM})\s*\)\s*(?P<op2>[&|])\s*(?P<n2>{NUM})|(?P<b>{FIELD})\s*(?P<op3>[&|])\s*(?P<n3>{NUM}))\s*\)*\s*;[ \t]*$");
    let re = rx(&[&cs(&pat)], 0);
    let g = |c: &Caps, n: &str| grp(clean, c, re.names[n]).map(|x| x.to_vec());
    let mut out = vec![];
    for c in finditer(&re, clean, lo, hi) {
        let (start, end) = span(&c, 0);
        let (field, steps) = if let Some(a) = g(&c, "a") {
            (a, vec![(g(&c, "op1").unwrap(), g(&c, "n1").unwrap()), (g(&c, "op2").unwrap(), g(&c, "n2").unwrap())])
        } else {
            (g(&c, "b").unwrap(), vec![(g(&c, "op3").unwrap(), g(&c, "n3").unwrap())])
        };
        let lhs = g(&c, "lhs").unwrap();
        if norm(&field) != norm(&lhs) { continue; }
        out.push(Hit { start, end, indent: g(&c, "indent").unwrap(), lhs, ty: g(&c, "type").unwrap(), field, steps });
    }
    out
}

fn cast_hits(clean: &[char], source: &[char], lo: usize, hi: usize) -> Vec<Hit> {
    let cast = rx(&[&cs(&format!(r"(?m)^(?P<indent>[ \t]*)(?P<lhs>\*\s*\(\(\s*(?P<type>{IDS}(?:\s+{IDS})*)\s*\*\s*\)\s*\([^;=]*\))\s*=(?!=)\s*(?P<rhs>[^;]*);[ \t]*$"))], 0);
    let lhs_ok = cs(r"\*\s*\(\(\s*[A-Za-z_][\w ]*\*\s*\)\s*\(\(\(\s*char\s*\*\s*\).*\)\s*\+\s*(?:0[xX][0-9A-Fa-f]+|\d+)\s*\)\s*\)");
    let lead = word_re(r"^\(\s*[A-Za-z_]\w*\s*\)(?=\()");
    let mut hits = vec![];
    for f in finditer(&cast, clean, lo, hi) {
        let (start, end) = span(&f, 0);
        let (ls, le) = span(&f, 2);
        let lhs = source[ls..le].to_vec();
        if fullmatch(&[&lhs_ok], DOTALL, &lhs).is_none() { continue; }
        let (rs, re_) = span(&f, 4);
        let mut rhs = norm(&source[rs..re_]);
        let key = escape(&norm(&lhs));
        rhs = sub(&lead, &[], &rhs, 0);
        let two = fullmatch(&[&cs(r"\(*\("), &key, &cs(&format!(r"([&|])({CNUM})\)([&|])({CNUM})\)*"))], 0, &rhs);
        let one = if two.is_none() { fullmatch(&[&cs(r"\(*"), &key, &cs(&format!(r"([&|])({CNUM})\)*"))], 0, &rhs) } else { None };
        let count = |ch: char| rhs.iter().filter(|&&c| c == ch).count();
        if (two.is_none() && one.is_none()) || count('(') != count(')') { continue; }
        let (field, steps) = if let Some(t) = &two {
            let gg = |n| grp(&rhs, t, n).unwrap().to_vec();
            (lhs.clone(), vec![(gg(1), gg(2)), (gg(3), gg(4))])
        } else {
            let t = one.as_ref().unwrap();
            (lhs.clone(), vec![(grp(&rhs, t, 1).unwrap().to_vec(), grp(&rhs, t, 2).unwrap().to_vec())])
        };
        hits.push(Hit { start, end, indent: grp(clean, &f, 1).unwrap().to_vec(), lhs, ty: grp(clean, &f, 3).unwrap().to_vec(), field, steps });
    }
    hits
}

/// `_declaration_spots`: (offset, indent) of the places a new local can go in the declarations that open the body.
fn declaration_spots(text: &[char], start: usize) -> Vec<(usize, Vec<char>)> {
    let decl = cs(&format!(r"[ \t]*(?:register\s+|const\s+|unsigned\s+|signed\s+)*{IDS}(?:[ \t]+\**[ \t]*|[ \t]*\*+[ \t]*){IDS}(?:\[[^\]]*\])?[ \t]*;[ \t]*$"));
    let kw = word_re(r"(?:struct|union)\b");
    let brace = find_ch(text, '{', start, text.len());
    // `text.find('\n', text.find('{', start))`: a missing `{` is -1, which searches from the last character.
    let from = brace.unwrap_or(text.len().saturating_sub(1));
    let mut pos = find_ch(text, '\n', from, text.len()).map_or(0, |p| p + 1);
    let first = pos;
    let (mut ends, mut depth, mut inside): (Vec<(usize, usize, Vec<char>)>, i64, bool) = (vec![], 0, false);
    let indent_of = |line: &[char]| line.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect::<Vec<char>>();
    while pos < text.len() {
        let end = find_ch(text, '\n', pos, text.len()).unwrap_or(text.len());
        let line = &text[pos..end];
        let stripped = strip(line);
        if inside || kw.match_at(stripped, 0).is_some() {
            inside = true;
            depth += stripped.iter().filter(|&&c| c == '{').count() as i64 - stripped.iter().filter(|&&c| c == '}').count() as i64;
            if depth == 0 && stripped.last() == Some(&';') {
                inside = false;
                ends.push((pos, end + 1, indent_of(line)));
            }
        } else if !stripped.is_empty() {
            if !(fullmatch(&[&decl], 0, line).is_some() && !line.contains(&'=')) { break; }
            ends.push((pos, end + 1, indent_of(line)));
        }
        pos = end + 1;
    }
    let indent = ends.last().map_or(cs("  "), |e| e.2.clone());
    let mut spots = vec![(ends.last().map_or(first, |e| e.1), indent.clone())];
    if ends.len() > 1 { spots.push((ends.last().unwrap().0, indent.clone())); }
    spots.push((first, indent));
    let mut uniq: Vec<(usize, Vec<char>)> = vec![];
    for s in spots { if !uniq.contains(&s) { uniq.push(s); } }
    uniq
}

fn rows(h: &Hit, local: &[char]) -> (Vec<char>, Vec<Vec<char>>, Vec<char>) {
    let load = join(&[&h.indent, local, &cs(" = "), &h.lhs, &cs(";")]);
    let middle = h.steps.iter().map(|(op, n)| join(&[&h.indent, local, &cs(" "), op, &cs("= "), n, &cs(";")])).collect();
    (load, middle, join(&[&h.indent, &h.lhs, &cs(" = "), local, &cs(";")]))
}

/// `_preceding`: line starts of up to two single-line statements right above `start` that do not mention `lhs`.
fn preceding(clean: &[char], start: usize, lhs: &[char]) -> Vec<usize> {
    let kw = word_re(r"(?:return|goto|break|continue)\b");
    let key = norm(lhs);
    let (mut spots, mut cursor) = (vec![], start);
    while spots.len() < 2 {
        let e = cursor as isize - 1;
        let e = if e < 0 { (e + clean.len() as isize).max(0) as usize } else { e as usize };
        let line = rfind_ch(clean, '\n', 0, e).map_or(0, |p| p + 1);
        let text = strip(&clean[line.min(clean.len())..clamp(clean, cursor).max(line.min(clean.len()))]);
        let nt = norm(text);
        if text.is_empty() || text.last() != Some(&';') || text.contains(&'{') || text.contains(&'}')
            || kw.match_at(text, 0).is_some() || find_sub(&nt, &key, 0).is_some() { break; }
        spots.push(line);
        cursor = line;
    }
    spots
}

fn lines_join(parts: &[Vec<char>]) -> Vec<char> { parts.join(&'\n') }

/// `variants(source, name)`. `None`: Python raises (never, today): reserved.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let mut hits = stmt_hits(&clean, opening, sp.1);
    hits.extend(cast_hits(&clean, source, opening, sp.1));
    if hits.is_empty() || word_re(r"\brmw_value\b").search(&clean, 0).is_some() { return Some(vec![]); }
    let local = cs("rmw_value");
    let build = |h: &Hit, mode: &str, place: usize| -> Option<Vec<char>> {
        let (load, middle, store) = rows(h, &local);
        let above = if mode.is_empty() { vec![] } else { preceding(&clean, h.start, &h.lhs) };
        if !mode.is_empty() && above.is_empty() { return None; }
        let all_mid = |extra: &[Vec<char>]| { let mut v = middle.clone(); v.extend_from_slice(extra); v };
        let (head, rest) = match mode {
            "load" => (join(&[&load, &cs("\n")]), lines_join(&all_mid(&[store.clone()]))),
            "steps" => { let mut v = vec![load.clone()]; v.extend(middle.clone()); (join(&[&lines_join(&v), &cs("\n")]), store.clone()) }
            _ => { let mut v = vec![load.clone()]; v.extend(all_mid(&[store.clone()])); (vec![], lines_join(&v)) }
        };
        let mut text = join(&[&source[..h.start], &rest, &source[h.end..]]);
        if !mode.is_empty() {
            let a = *above.last().unwrap();
            text = join(&[&text[..a], &head, &text[a..]]);
        }
        let spots = declaration_spots(&text, sp.0);
        if place >= spots.len() { return None; }
        let (at, indent) = &spots[place];
        let at = clamp(&text, *at);
        Some(join(&[&text[..at], indent, &h.ty, &cs(" rmw_value;\n"), &text[at..]]))
    };
    let mut out: Vec<Vec<char>> = vec![];
    for mode in ["", "load", "steps"] {
        for place in 0..3 {
            for h in &hits {
                if let Some(t) = build(h, mode, place) { if !t.is_empty() && !out.contains(&t) { out.push(t); } }
            }
        }
    }
    out.truncate(LIMIT);
    Some(out.into_iter().map(|t| (cs(FAMILY), t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rmw_user_local_steps.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
