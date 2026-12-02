//! guard_symbol_pointer.py: a global table read inside a guarded loop through a pointer the guard's block sets, and a table alias
//! as one function-level pointer. `variants(source, name, header='')` is complete except where the Python raises (an unbalanced
//! `while (` condition after a `do { }`): `variants` returns `None` there, the dispatch says `ni`.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, Edit};
use super::wave3_m_util::{fullmatch, rfind_ch};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "guard_symbol_pointer";
const ALIAS_FAMILY: &str = "guard_alias_pointer";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:unsigned\s+(?:int|short|char)|s32|u32|s16|u16|s8|u8|int|short|f32)";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

pub fn close_at(text: &[char], at: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for i in at..text.len() {
        depth += (text[i] == left) as i64 - (text[i] == right) as i64;
        if depth == 0 {
            return Some(i);
        }
    }
    None
}

fn globals(text: &[char]) -> Vec<(Text, Text)> {
    let r = re_m(&format!(r"^[ \t]*extern\s+({TYPE})\s+({IDENT})\s*\[[^\]]*\]\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in r.find_all(text) {
        let ty = text[m[2].unwrap()..m[3].unwrap()].to_vec();
        let nm = text[m[4].unwrap()..m[5].unwrap()].to_vec();
        match out.iter_mut().find(|(k, _)| *k == nm) {
            Some(e) => e.1 = ty,
            None => out.push((nm, ty)),
        }
    }
    out
}

fn lookup<'a>(tables: &'a [(Text, Text)], k: &[char]) -> Option<&'a Text> {
    tables.iter().find(|(n, _)| n == k).map(|(_, v)| v)
}

pub fn fresh(clean: &[char], stem: &str) -> Option<String> {
    for n in ["", "2", "3", "4"] {
        if re(&format!(r"\b{stem}{n}\b")).search(clean, 0).is_none() {
            return Some(format!("{stem}{n}"));
        }
    }
    None
}

pub fn if_blocks(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let region = slice(clean, lo, hi);
    for guard in re(r"\bif\s*\(").find_all(region) {
        let cond_open = lo + guard[1].unwrap() - 1;
        let Some(cond_close) = close_at(clean, cond_open, '(', ')') else { continue };
        let Some(brace) = re(r"\s*\{").match_at(clean, cond_close + 1) else { continue };
        let opening = brace[1].unwrap() - 1;
        if let Some(closing) = close_at(clean, opening, '{', '}') {
            out.push((opening, closing));
        }
    }
    out
}

fn find_nl(t: &[char], from: usize) -> isize {
    (from..t.len()).find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

fn indent_at(t: &[char], at: usize) -> Text {
    t[at.min(t.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

pub fn after_declarations(clean: &[char], opening: usize, closing: usize) -> usize {
    let mut at = (find_nl(clean, opening) + 1) as usize;
    let decl = format!(r"[ \t]*(?:{TYPE}|struct\s+{IDENT})\s*\**\s*{IDENT}\s*(?:\[[^\]]*\])?\s*(?:=[^;]*)?;[ \t]*");
    while at < closing {
        let line_end = find_nl(clean, at);
        let line: &[char] = if line_end < 0 {
            // Python's `clean[at:-1]`
            slice(clean, at, clean.len().saturating_sub(1))
        } else {
            slice(clean, at, line_end as usize)
        };
        if line.iter().all(|&c| py_isspace(c)) || fullmatch(&[&cs(&decl)], 0, line).is_none() {
            break;
        }
        at = (line_end + 1) as usize;
    }
    at
}

fn symbol_children(source: &[char], clean: &[char], lo: usize, hi: usize, tables: &[(Text, Text)]) -> Option<Vec<(&'static str, Text)>> {
    let mut out = vec![];
    for (opening, closing) in if_blocks(clean, lo, hi) {
        let block = slice(clean, opening + 1, closing);
        for lp in re(r"\bdo\s*\{").find_all(block) {
            let body_open = opening + 1 + lp[1].unwrap() - 1;
            let body_close = close_at(clean, body_open, '{', '}');
            let tail = match body_close {
                Some(c) if c != 0 => re(r"\s*while\s*\(").match_at(clean, c + 1),
                _ => None,
            };
            let Some(tail) = tail else { continue };
            let cond_open = tail[1].unwrap() - 1;
            let cond_close = close_at(clean, cond_open, '(', ')')?; // None: the Python's `None + 1` raises
            let cond = slice(clean, cond_open, cond_close + 1);
            for read in re(&format!(r"(?<![\w.>])({IDENT})\s*\[")).find_all(cond) {
                let table = &cond[read[2].unwrap()..read[3].unwrap()];
                let Some(kind) = lookup(tables, table) else { continue };
                let Some(stem) = fresh(clean, "tp") else { continue };
                let first = (find_nl(clean, opening) + 1) as usize;
                let indent = indent_at(clean, first);
                let after = after_declarations(clean, opening, closing);
                let useit: Edit = (cond_open + read[2].unwrap(), cond_open + read[3].unwrap(), cs(&stem));
                let mut ats = vec![after];
                if first != after {
                    ats.push(first);
                }
                for at in ats {
                    let ins = [&indent[..], kind, &cs(" *"), &cs(&stem), &cs(" = "), table, &cs(";\n")].concat();
                    out.push((FAMILY, edit(source, &[(at, at, ins), useit.clone()])));
                }
            }
        }
    }
    Some(out)
}

fn alias_children(source: &[char], clean: &[char], lo: usize, hi: usize, tables: &[(Text, Text)]) -> Vec<(&'static str, Text)> {
    let region = slice(clean, lo, hi);
    let mut out = vec![];
    for alias in re_m(&format!(r"^  ({IDENT})\s*=\s*({IDENT})\s*;")).find_all(region) {
        let var = &region[alias[2].unwrap()..alias[3].unwrap()];
        let table = &region[alias[4].unwrap()..alias[5].unwrap()];
        if lookup(tables, table).is_none() {
            continue;
        }
        let v = st(var);
        let sets = re(&format!(r"(?<![\w.>]){v}\s*=(?!=)")).find_all(region);
        let declared = re_m(&format!(r"^[ \t]*({TYPE})\s*\*\s*{v}\s*;")).search(region, 0);
        let Some(declared) = declared.filter(|_| sets.len() == 1) else { continue };
        let kind = region[declared[2].unwrap()..declared[3].unwrap()].to_vec();
        let Some(stem) = fresh(clean, "gp") else { continue };
        let mut sites: Vec<Edit> = vec![];
        let decl_re = re_m(&format!(r"^([ \t]*)({TYPE}\s*\*\s*)({IDENT})\s*=([^;]*\b{v}\b[^;]*);"));
        let sub_re = re(&format!(r"(?<![\w.>]){v}\b"));
        for (opening, closing) in if_blocks(clean, lo, hi) {
            let blk = slice(clean, opening + 1, closing);
            for d in decl_re.find_all(blk) {
                let (start, end) = (opening + 1 + d[0].unwrap(), opening + 1 + d[1].unwrap());
                if sites.iter().any(|s| s.0 == start) {
                    continue;
                }
                let g = |n: usize| &blk[d[2 * n].unwrap()..d[2 * n + 1].unwrap()];
                let expr_src = slice(source, opening + 1 + d[8].unwrap(), opening + 1 + d[9].unwrap());
                let mut expr = vec![];
                let mut last = 0;
                for m in sub_re.find_all(expr_src) {
                    expr.extend_from_slice(&expr_src[last..m[0].unwrap()]);
                    expr.extend(cs(&stem));
                    last = m[1].unwrap();
                }
                expr.extend_from_slice(&expr_src[last..]);
                let text = [g(1), g(2), g(3), &cs("; "), &cs(&stem), &cs(" = "), table, &cs("; "), g(3), &cs(" ="), &expr, &cs(";")].concat();
                sites.push((start, end, text));
            }
        }
        if sites.is_empty() {
            continue;
        }
        let declare_at = rfind_ch(clean, '\n', 0, declared[0].unwrap() + lo).map_or(0, |p| p + 1);
        let new_decl: Edit = (declare_at, declare_at, [&cs("  "), &kind[..], &cs(" *"), &cs(&stem), &cs(";\n")].concat());
        let groups: Vec<Vec<Edit>> = if sites.len() <= 4 {
            (1..(1usize << sites.len())).rev().map(|mask| sites.iter().enumerate().filter(|(b, _)| mask >> b & 1 == 1).map(|(_, s)| s.clone()).collect()).collect()
        } else {
            let mut g = vec![sites.clone()];
            for b in 0..sites.len() {
                g.push(sites.iter().enumerate().filter(|(i, _)| *i != b).map(|(_, s)| s.clone()).collect());
            }
            for s in &sites {
                g.push(vec![s.clone()]);
            }
            g
        };
        for mut group in groups {
            group.sort();
            let mut all = vec![new_decl.clone()];
            all.extend(group);
            out.push((ALIAS_FAMILY, edit(source, &all)));
        }
    }
    out
}

/// `variants(source, name, header='')`; `None`: the Python raises.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, lo, hi) = (&part.clean, part.opening + 1, part.end.wrapping_sub(1));
    if re(r"\bvolatile\b").search(slice(clean, lo, hi), 0).is_some() {
        return Some(vec![]);
    }
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let tables = globals(&all);
    if tables.is_empty() {
        return Some(vec![]);
    }
    let mut out = symbol_children(source, clean, lo, hi, &tables)?;
    out.extend(alias_children(source, clean, lo, hi, &tables));
    let mut kept: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<&Text> = vec![];
    for (family, text) in &out {
        if text != source && !seen.contains(&text) {
            seen.push(text);
            kept.push((cs(family), text.clone()));
        }
    }
    kept.truncate(LIMIT * 4);
    Some(kept)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_symbol_pointer.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(match variants(&text(a[0]), &text(a[1]), &header) {
                Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
                None => "ni".into(),
            })
        }
        _ => None,
    }
}
#[allow(dead_code)]
fn _unused() { let _ = (finditer, escape); }
