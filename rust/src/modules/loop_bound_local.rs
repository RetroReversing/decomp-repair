//! loop_bound_local.py: a loop bound that is a global read, held in a local set above the loop.
//! Public: [`variants`]`(source, name, header)`. Complete. `None` (`ni`): the Python raises (a function with no indented line
//! for `_insert_declaration`) or a global's name has a non-ASCII letter (`str.lower` is not ported for those).
use super::integer_repair_support::{edit, view, View, IDENT};
use super::local_weight_ladder::declaration;
use super::pattern_repairs::{finditer, group, lstrip, re, re_m, rstrip, slice, slice_from, span};
use super::wave3_m_util::strip;
use super::cs;
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type R<T> = Option<T>;

const FAMILY: &str = "loop_bound_global_local";
const LIMIT: usize = 4;
const SCALAR: [&str; 15] = ["s8", "u8", "s16", "u16", "s32", "u32", "f32", "int", "char", "short", "long", "float", "unsigned", "s64", "u64"];
const PLAIN: [&str; 12] = ["if", "else", "while", "for", "do", "switch", "return", "goto", "break", "continue", "case", "default"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn find_sub(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() {
        return (from <= hay.len()).then_some(from);
    }
    (from..hay.len().saturating_sub(needle.len() - 1)).find(|&p| hay[p..].starts_with(needle))
}

fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z")).match_at(t, 0)
}

/// `_global_types(header)`: `name -> type` of the scalar `extern T D_x;` declarations.
fn global_types(header: &[char]) -> Vec<(Text, Text)> {
    let pat = re_m(&format!(r"^\s*extern\s+((?:(?:const|unsigned|signed)\s+)*{IDENT})\s+(D_\w+)\s*;"));
    let mut out: Vec<(Text, Text)> = vec![];
    for m in finditer(&pat, header, 0, header.len()) {
        let kind = group(header, &m, 1);
        let last = kind.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()).last().unwrap_or(&[]);
        if !SCALAR.contains(&st(last).as_str()) {
            continue;
        }
        let name = group(header, &m, 2).to_vec();
        let ty = strip(kind).to_vec();
        match out.iter_mut().find(|(k, _)| *k == name) {
            Some(e) => e.1 = ty,
            None => out.push((name, ty)),
        }
    }
    out
}

/// `local_split_reuse._insert_declaration(source, part, declaration)`.
fn insert_declaration(source: &[char], part: &View, decl: &str) -> R<Text> {
    let clean = &part.clean;
    let at = part.opening + 1;
    let mut end = at;
    let region = slice(clean, at, part.end);
    for line in region.split(|c| *c == '\n').skip(1) {
        let stripped = strip(line);
        let at_line: isize = if line.is_empty() {
            end as isize
        } else {
            find_sub(clean, line, end).map_or(-1, |p| p as isize)
        };
        if stripped.is_empty() {
            continue;
        }
        let first = stripped.split(|c| py_isspace(*c)).find(|w| !w.is_empty());
        let ok = declaration(line).is_some()
            || (fullmatch(r"[\w\s*\[\]]+;", stripped).is_some() && !PLAIN.contains(&st(first.unwrap()).as_str()));
        if !ok {
            break;
        }
        end = (at_line + line.len() as isize).max(0) as usize;
    }
    let tail = slice_from(source, part.opening);
    let m = re(r"\n([ \t]*)\S").search(tail, 0)?;
    let ind = group(tail, &m, 1);
    let indent = if ind.is_empty() { "    ".to_string() } else { st(ind) };
    Some(edit(source, &[(end, end, cs(&format!("\n{indent}{decl}")))]))
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> R<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    if re_m(r"\b(?:volatile|asm|__asm__|goto)\b|^\s*#").search(slice(clean, part.opening, part.end), 0).is_some() {
        return Some(vec![]);
    }
    let mut all = header.to_vec();
    all.push('\n');
    all.extend_from_slice(source);
    let types = global_types(&all);
    let ident = re(IDENT);
    let mut used: BTreeSet<Text> = ident
        .find_all(slice(clean, part.opening, part.end))
        .iter()
        .map(|m| clean[part.opening + m[0].unwrap()..part.opening + m[1].unwrap()].to_vec())
        .collect();
    let test_re = format!(r"({IDENT})\s*(<=?|!=|>=?)\s*(D_\w+)|(D_\w+)\s*(>=?|<=?)\s*({IDENT})");
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut out: Vec<(String, Text)> = vec![];
    for lp in finditer(&re(r"\b(while|for)\s*\("), clean, part.opening + 1, part.end) {
        let (ls, le) = span(&lp, 0);
        let (mut depth, mut i) = (1i64, le);
        while i < part.end && depth != 0 {
            depth += match clean[i] { '(' => 1, ')' => -1, _ => 0 };
            i += 1;
        }
        if depth != 0 {
            continue;
        }
        let (lo, hi) = (le, i - 1);
        let is_for = group(clean, &lp, 1) == &cs("for")[..];
        let header_text = slice(clean, lo, hi);
        let semis = header_text.iter().filter(|&&c| c == ';').count();
        let test: Text = if is_for && semis >= 2 { header_text.split(|&c| c == ';').nth(1).unwrap().to_vec() } else { header_text.to_vec() };
        let base = lo + if is_for { find_sub(header_text, &test, 0).unwrap() } else { 0 };
        let Some(m) = fullmatch(&test_re, strip(&test)) else { continue };
        let stripped = strip(&test);
        let glob: Text = match (m[6], m[8]) {
            (Some(a), _) if m[6].is_some() => stripped[a..m[7].unwrap()].to_vec(),
            (_, Some(a)) => stripped[a..m[9].unwrap()].to_vec(),
            _ => unreachable!(),
        };
        let Some((_, kind)) = types.iter().find(|(k, _)| *k == glob) else { continue };
        let Some(opening) = clean[hi.min(clean.len())..].iter().position(|&c| c == '{').map(|p| p + hi) else { continue };
        if !strip(slice(clean, hi + 1, opening)).is_empty() {
            continue;
        }
        let (mut depth, mut end) = (0i64, opening);
        while end < part.end {
            depth += match clean[end] { '{' => 1, '}' => -1, _ => 0 };
            if depth == 0 {
                break;
            }
            end += 1;
        }
        let inside = slice(clean, opening, end + 1);
        let g = st(&super::escape(&glob));
        if call.search(inside, 0).is_some() || re(&format!(r"\b{g}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)")).search(inside, 0).is_some() {
            continue;
        }
        if !glob.iter().all(|c| c.is_ascii()) {
            return None;
        }
        let local = cs(&format!("n_{}", st(&glob[2..]).to_ascii_lowercase()));
        if used.contains(&local) {
            continue;
        }
        let at = ls;
        let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        if !strip(&source[line..at]).is_empty() {
            continue;
        }
        if group(clean, &lp, 1) == &cs("while")[..] && lstrip(slice_from(clean, hi + 1)).first() == Some(&';') {
            continue;
        }
        let indent: Text = source[line..at].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let k = base + find_sub(&test, &glob, 0).unwrap();
        let mut set = indent;
        set.extend_from_slice(&local);
        set.extend(cs(" = "));
        set.extend_from_slice(&glob);
        set.extend(cs(";\n"));
        let child = edit(source, &[(k, k + glob.len(), local.clone()), (line, line, set)]);
        if let Some(moved) = view(&child, name) {
            let decl = format!("{} {};", st(kind), st(&local));
            out.push((FAMILY.to_string(), insert_declaration(&child, &moved, &decl)?));
            used.insert(local);
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for item in out {
        if item.1[..] != source[..] && !result.contains(&item) {
            result.push(item);
        }
    }
    result.truncate(LIMIT);
    let _ = rstrip(&[]);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_bound_local.variants" => {
            if a.len() < 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(variants(&text(a[0]), &text(a[1]), &header).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
