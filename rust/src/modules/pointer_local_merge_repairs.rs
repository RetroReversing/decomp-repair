//! pointer_local_merge_repairs.py: two pointer locals that take turns, written as one variable.
//! `variants` answers `None` ("keep the Python") when no newline follows the body's `{` (Python then loops on `find` = -1).
use super::integer_repair_support::{view, IDENT};
use super::line_scan::apply;
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from, Edit};
use super::wave3_m_util::grp;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "pointer_local_merge";
const LIMIT: usize = 8;

fn py_strip(t: &[char]) -> &[char] {
    use crate::scan::py_isspace;
    let a = t.iter().take_while(|&&c| py_isspace(c)).count();
    let b = t.len() - t[a..].iter().rev().take_while(|&&c| py_isspace(c)).count();
    &t[a..b.max(a)]
}

fn norm(t: &[char]) -> Vec<Text> {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}

/// `_mentions(clean, name, start, end)` as `(start, end)` offsets relative to `start`.
fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let esc: String = escape(name).iter().collect();
    let seg = slice(clean, start, end);
    re(&format!(r"(?<![\w.>]){esc}\b")).find_all(seg).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

struct Decl {
    start: usize,
    end: usize,
    ty: Text,
    name: Text,
}

/// `variants(source, name, header='')`; the header is unused, as in Python.
pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end - 1);
    let generic = re(r"(?:[ \t]*[A-Za-z_][\w \t*]*[\w\]](?:\s*\[[^\]]*\])?\s*;[ \t]*)\Z");
    let decl_re = re_m(&format!(r"^[ \t]*((?:{IDENT}[ \t]+)*{IDENT}[ \t]*\*+)[ \t]*({IDENT})[ \t]*;[ \t]*\n"));
    let mut decls: Vec<Decl> = vec![];
    let nl = |from: usize| -> Option<usize> { clean.get(from..)?.iter().position(|&c| c == '\n').map(|p| p + from) };
    let mut at = nl(start)? + 1;
    while at < end {
        let line_end = nl(at)?;
        let line = slice(clean, at, line_end);
        if !py_strip(line).is_empty() && generic.match_at(line, 0).is_none() {
            break;
        }
        if let Some(m) = decl_re.match_at(clean, at) {
            decls.push(Decl { start: m[0].unwrap(), end: m[1].unwrap(), ty: grp(clean, &m, 1).unwrap().to_vec(), name: grp(clean, &m, 2).unwrap().to_vec() });
        }
        at = line_end + 1;
    }
    if decls.len() < 2 {
        return Some(vec![]);
    }
    let body_start = at;
    let kw = re(r"\b(?:volatile|register)\b");
    // (name, decl index, first mention, last mention); a repeated name keeps its first position, as a dict does
    let mut info: Vec<(Text, usize, usize, usize)> = vec![];
    for (di, d) in decls.iter().enumerate() {
        let esc: String = escape(&d.name).iter().collect();
        if kw.search(&d.ty, 0).is_some() || re(&format!(r"&\s*{esc}\b")).search(slice(clean, body_start, end), 0).is_some() {
            continue;
        }
        let hits = mentions(clean, &d.name, body_start, end);
        let Some(first) = hits.first() else { continue };
        if re(r"\s*=(?!=)").match_at(slice(clean, body_start + first.1, end), 0).is_none() {
            continue;
        }
        let val = (d.name.clone(), di, body_start + first.0, body_start + hits.last().unwrap().0);
        match info.iter_mut().find(|e| e.0 == d.name) {
            Some(e) => *e = val,
            None => info.push(val),
        }
    }
    let mut ranked: Vec<(usize, Text, Text)> = vec![];
    for (a, da, _, last_a) in &info {
        for (b, db, first_b, _) in &info {
            if a != b && norm(&decls[*da].ty) == norm(&decls[*db].ty) && last_a < first_b {
                ranked.push((first_b - last_a, a.clone(), b.clone()));
            }
        }
    }
    ranked.sort();
    let mut out = vec![];
    for (_, a, b) in ranked.into_iter().take(LIMIT) {
        let (_, di, _, _) = info.iter().find(|e| e.0 == b).unwrap();
        let db = &decls[*di];
        let mut edits: Vec<Edit> = vec![(db.start, db.end, vec![])];
        for (s, e) in mentions(clean, &b, body_start, end) {
            edits.push((body_start + s, body_start + e, a.clone()));
        }
        out.push((FAMILY.to_string(), apply(source, &edits)));
    }
    let _ = (slice_from, finditer, cs);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "pointer_local_merge_repairs.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
