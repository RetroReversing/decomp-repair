//! dead_local_constant_compare.py: a compare against a literal, written through a local that is assigned something else
//! right after the compare. Texts are `&[char]`; `variants` answers `None` ("ni") where Python's `_value` raises or the
//! literal does not fit an `i128`.
use super::integer_repair_support::{edit, locals_for, refs, view, View, IDENT, NUMBER};
use super::pattern_repairs::{close, close_paren, finditer, re, rstrip, slice, slice_from};
use super::sentinel_local_repairs::value;
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "dead_local_constant_compare";
const LIMIT: usize = 8;

fn limit(kind: &[char]) -> i128 {
    let bits = if re(r"char|8$").search(kind, 0).is_some() { 8 } else if re(r"short|16$").search(kind, 0).is_some() { 16 } else { 32 };
    (1i128 << (bits - 1)) - 1
}

fn esc(t: &[char]) -> String { escape(t).iter().collect() }

fn statement_start(clean: &[char], pos: usize, opening: usize) -> bool {
    let before = rstrip(slice(clean, opening + 1, pos));
    before.is_empty() || ";{}".contains(*before.last().unwrap())
}

fn dead_after(part: &View, name: &[char], stop: usize, assign: usize) -> bool {
    let clean = &part.clean;
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    for jump in goto.find_all(slice(clean, stop, assign)) {
        let label_name = &slice(clean, stop, assign)[jump[2].unwrap()..jump[3].unwrap()];
        let Some(label) = re(&format!(r"(?<![\w.]){}\s*:(?!:)", esc(label_name))).search(slice(clean, part.opening, part.end), 0) else { return false };
        let place = part.opening + label[1].unwrap();
        if place < stop { return false; }
        if place <= assign { continue; }
        let tail = slice(clean, place, part.end);
        let Some(ret) = re(r"\breturn\b").search(tail, 0) else { return false };
        if re(&format!(r"\b{}\b", esc(name))).search(&tail[..ret[0].unwrap()], 0).is_some() { return false; }
    }
    true
}

/// `variants(source, name, header='')`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re(r"\b(?:for|while|do|asm|__asm__)\b").search(part.body(), 0).is_some() { return Some(vec![]); }
    let clean = &part.clean;
    let region = slice(clean, part.opening, part.end);
    let goto = re(&format!(r"\bgoto\s+({IDENT})\s*;"));
    for jump in goto.find_all(region) {
        let n = &region[jump[2].unwrap()..jump[3].unwrap()];
        match re(&format!(r"(?<![\w.]){}\s*:(?!:)", esc(n))).search(region, 0) {
            Some(label) if label[0].unwrap() >= jump[0].unwrap() => {}
            _ => return Some(vec![]),
        }
    }
    let mut depths: Vec<i64> = vec![];
    let mut depth = 0i64;
    for &c in region { depths.push(depth); depth += (c == '{') as i64 - (c == '}') as i64; }
    let decls = locals_for(&part);
    let lit = format!(r"(?:\(\s*-\s*{NUMBER}\s*\)|-\s*{NUMBER}|{NUMBER})");
    let compare = re(&format!(r"(==|!=)\s*({lit})(?![\w.])|(?<![\w.)])({lit})\s*(==|!=)"));
    let mut result: Vec<(String, Text)> = vec![];
    for start in finditer(&re(r"\bif\s*\("), clean, part.opening, part.end) {
        let (ss, se) = (start[0].unwrap(), start[1].unwrap());
        let paren = se - 1;
        let Some(stop) = close_paren(clean, paren) else { continue };
        if !statement_start(clean, ss, part.opening) { continue; }
        let condition = slice(clean, paren, stop);
        let mut site: Option<(usize, usize, i128)> = None;
        for found in finditer(&compare, condition, 0, condition.len()) {
            let g = if found[4].is_some() { 2 } else { 3 };
            let (a, b) = (found[2 * g].unwrap(), found[2 * g + 1].unwrap());
            let v = value(&condition[a..b])?;
            if v > 0 { site = Some((paren + a, paren + b, v)); break; }
        }
        let Some(site) = site else { continue };
        for decl in &decls {
            let dname = decl.name(&part);
            let name_re = re(&format!(r"\b{}\b", esc(dname)));
            if site.2 > limit(decl.type_(&part)) || name_re.search(condition, 0).is_some() { continue; }
            let later: Vec<(usize, usize)> = refs(&part, decl).into_iter().filter(|h| h.0 >= stop).collect();
            let Some(&first) = later.first() else { continue };
            let Some(tail) = re(r"\s*=(?!=)([^;{}]*);").match_at(slice_from(clean, first.1), 0) else { continue };
            let tail_text = &slice_from(clean, first.1)[tail[2].unwrap()..tail[3].unwrap()];
            if name_re.search(tail_text, 0).is_some() || !statement_start(clean, first.0, part.opening)
                || depths[first.0 - part.opening] != depths[ss - part.opening]
                || !dead_after(&part, dname, stop, first.0) { continue; }
            let line = (super::csource::rfind_char(source, '\n', ss) + 1) as usize;
            let lead = slice(source, line, ss);
            let indent: Text = if super::csource::strip(lead).is_empty() { lead.iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect() } else { cs("  ") };
            let mut assign: Text = dname.to_vec();
            assign.extend(cs(" = "));
            assign.extend_from_slice(slice(source, site.0, site.1));
            assign.extend(cs(";\n"));
            assign.extend_from_slice(&indent);
            result.push((FAMILY.to_string(), edit(source, &[(ss, ss, assign), (site.0, site.1, dname.to_vec())])));
            if result.len() >= LIMIT { return Some(result); }
        }
    }
    let _ = close;
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "dead_local_constant_compare.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(v) => Some(list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".into()),
        },
        _ => None,
    }
}
