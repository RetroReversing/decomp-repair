//! row_loop_param_copies.py: a nested row loop written the way the game wrote it (parameters held in locals, the rotated
//! goto loop as a plain `while`). Complete for every argument except a parameter list Python itself chokes on or a
//! pad count beyond an `i128`: `variants` answers `None` there and dispatch hands back (`ni`).
use super::arm_block_support::{brace_pairs, statements};
use super::csource::strip;
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{finditer, group, py_int, re, rstrip, Edit};
use std::collections::BTreeSet;

type Text = Vec<char>;
const WHILE: &str = "row_loop_while";
const COPIES: &str = "param_copies";

fn t(x: &[char]) -> String { x.iter().collect() }
fn cs(s: &str) -> Text { s.chars().collect() }
fn lead(x: &[char]) -> Text { x.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect() }

fn rfind(x: &[char], c: char, lo: usize, hi: usize) -> Option<usize> { x[lo.min(x.len())..hi.min(x.len())].iter().rposition(|&y| y == c).map(|p| p + lo) }

fn while_repairs(source: &[char], part: &View) -> Vec<(String, Text)> {
    let mut out = vec![];
    let clean = &part.clean;
    let pairs: std::collections::HashMap<usize, usize> = brace_pairs(clean, part.opening as isize, part.end as isize).flatten().unwrap_or_default().into_iter().collect();
    let head = re(&format!(r"((?<![\w.])({IDENT})\s*=\s*0\s*;)\s*if\s*\(\s*({IDENT})\s*>\s*0\s*\)\s*\{{\s*(({IDENT})\s*=[^;{{}}]+;)\s*({IDENT})\s*:\s*\{{"));
    // groups: 1 set, 2 v, 3 n, 4 pre (5 its ident), 6 label
    for hit in finditer(&head, clean, part.opening, part.end) {
        let opening = hit[1].unwrap() - 1;
        let Some(&closing) = pairs.get(&opening) else { continue };
        let Some(brace) = rfind(clean, '{', hit[0].unwrap(), hit[8].unwrap()) else { continue };
        let Some(&outer) = pairs.get(&brace) else { continue };
        let (v, n, label) = (group(clean, &hit, 2), group(clean, &hit, 3), group(clean, &hit, 6));
        let tail = re(&format!(r"\s*if\s*\(\s*{}\s*<\s*{}\s*\)\s*goto\s+{}\s*;\s*", t(v), t(n), t(label)));
        let Some(tm) = tail.match_at(&clean[(closing + 1).min(clean.len())..], 0) else { continue };
        let gap_start = closing + 1 + tm[1].unwrap();
        if gap_start <= outer && !strip(&clean[gap_start..outer]).is_empty() { continue }
        let pre = strip(group(clean, &hit, 4)).to_vec();
        let body = rstrip(&clean[opening + 1..closing]);
        if !body.ends_with(&pre[..]) { continue }
        let body = rstrip(&source[opening + 1..closing]);
        let body = rstrip(&body[..body.len() - pre.len()]);
        let set_start = hit[2].unwrap();
        let line = source[..set_start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent = lead(&source[line..]);
        let mut prefix = indent.clone();
        prefix.extend(cs(&" ".repeat(8)));
        let trimmed: &[char] = { let a = body.iter().position(|&c| c != '\n').unwrap_or(body.len()); let b = body.iter().rposition(|&c| c != '\n').map_or(a, |p| p + 1); &body[a..b] };
        let inside: Vec<Text> = trimmed.split(|&c| c == '\n').map(|row| if row.starts_with(&prefix[..]) { row[4..].to_vec() } else { row.to_vec() }).collect();
        let mut text = group(clean, &hit, 1).to_vec();
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend(cs(&format!("while ({} < {}) {{\n", t(v), t(n))));
        text.extend_from_slice(&indent);
        text.extend(cs("    "));
        text.extend_from_slice(&pre);
        text.push('\n');
        text.extend(inside.join(&'\n'));
        text.push('\n');
        text.extend_from_slice(&indent);
        text.push('}');
        out.push((WHILE.to_string(), edit(source, &[(set_start, outer + 1, text)])));
    }
    out
}

fn parameters(clean: &[char], opening: usize, name: &[char]) -> Option<Vec<(Text, Text)>> {
    let head = re(&format!(r"\b{}\s*\(", t(&super::escape(name)))).search(&clean[..opening], 0);
    let Some(head) = head else { return Some(vec![]) };
    let last = rfind(clean, ')', 0, opening);
    let (mut pieces, mut depth, mut begin) = (vec![], 0i64, head[1].unwrap());
    let stop = last.map_or(0, |l| l);
    for at in head[1].unwrap()..stop.max(head[1].unwrap()) {
        let c = clean[at];
        depth += (c == '(') as i64 - (c == ')') as i64;
        if c == ',' && depth == 0 { pieces.push(clean[begin..at].to_vec()); begin = at + 1 }
    }
    pieces.push(if begin <= stop { clean[begin..stop].to_vec() } else { vec![] });
    let mut found = vec![];
    for piece in pieces {
        let piece = strip(&piece).to_vec();
        let names: Vec<Text> = re(IDENT).find_all(&piece).iter().map(|m| group(&piece, m, 0).to_vec()).collect();
        if !piece.is_empty() && piece != cs("void") && !names.is_empty() {
            let ident = if !super::pattern_repairs::contains(&piece, "(*") { names.last().unwrap().clone() } else {
                let m = re(&format!(r"\(\*\s*({IDENT})\s*\)")).search(&piece, 0)?;
                group(&piece, &m, 1).to_vec()
            };
            found.push((piece, ident));
        }
    }
    Some(found)
}

fn sub_word(text: &[char], ident: &[char], with: &[char]) -> Text {
    let mut out = vec![];
    let mut at = 0;
    for m in re(&format!(r"\b{}\b", t(ident))).find_all(text) { out.extend_from_slice(&text[at..m[0].unwrap()]); out.extend_from_slice(with); at = m[1].unwrap() }
    out.extend_from_slice(&text[at..]);
    out
}

fn copies(source: &[char], name: &[char], part: &View) -> Option<Vec<(String, Text)>> {
    let clean = &part.clean;
    let body = &clean[part.opening + 1..part.end - 1];
    if re(r"\b(?:while|for|do|goto)\b").search(body, 0).is_none() { return Some(vec![]) }
    let mut params = vec![];
    for (text, ident) in parameters(clean, part.opening, name)? {
        if re(&format!(r"\b{}\b", t(&ident))).search(body, 0).is_some() { params.push((text, ident)) }
    }
    if params.len() < 2 { return Some(vec![]) }
    for (_, i) in &params {
        let i = t(i);
        if re(&format!(r"(?<![\w.>&]){i}\s*(?:[-+*/|&^]|<<|>>)?=(?!=)|(?&)\s*{i}\b|(?:\+\+|--)\s*{i}\b|\b{i}\s*(?:\+\+|--)")).search(body, 0).is_some() { return Some(vec![]) }
    }
    let units = statements(clean, part.opening as isize + 1, part.end as isize - 1)?;
    let decl = re(&format!(r"(?:(?:unsigned|signed|const|volatile|struct)\s+)*{IDENT}(?:\s+{IDENT})*\s+[^=;()]*\s*;\Z"));
    let Some(first) = units.iter().find(|(a, b)| decl.match_at(&clean[*a..*b], 0).is_none()).map(|u| u.0) else { return Some(vec![]) };
    let mut names: Vec<(Text, Text, Text)> = vec![]; // (ident, fresh, declaration)
    for (text, ident) in &params {
        let mut fresh = ident.clone();
        fresh.extend(cs("_copy"));
        if re(&format!(r"\b{}\b", t(&fresh))).search(clean, 0).is_some() { return Some(vec![]) }
        let d = sub_word(text, ident, &fresh);
        match names.iter_mut().find(|n| &n.0 == ident) { Some(n) => { n.1 = fresh; n.2 = d } None => names.push((ident.clone(), fresh, d)) }
    }
    let line = source[..first].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = lead(&source[line..]);
    let decl_at = source[part.opening..].iter().position(|&c| c == '\n').map_or(0, |p| p + part.opening + 1);
    let mut declarations: Text = vec![];
    let mut sets: Text = vec![];
    for (ident, fresh, d) in &names {
        declarations.extend_from_slice(&indent); declarations.extend_from_slice(d); declarations.extend(cs(";\n"));
        sets.extend_from_slice(&indent); sets.extend_from_slice(fresh); sets.extend(cs(" = ")); sets.extend_from_slice(ident); sets.extend(cs(";\n"));
    }
    let mut base: Vec<Edit> = vec![];
    let wanted: BTreeSet<&Text> = names.iter().map(|n| &n.0).collect();
    for m in re(IDENT).find_all(&clean[first..part.end - 1]) {
        let id = group(&clean[first..part.end - 1], &m, 0).to_vec();
        if wanted.contains(&id) {
            let fresh = names.iter().find(|n| n.0 == id).unwrap().1.clone();
            base.push((first + m[0].unwrap(), first + m[1].unwrap(), fresh));
        }
    }
    let pad = re(r"[ \t]*s32\s+pad\[\d+\];\n").match_at(&source[decl_at..], 0);
    let at = decl_at + pad.map_or(0, |p| p[1].unwrap());
    base.push((at, at, declarations));
    base.push((line, line, sets));
    let mut out = vec![(COPIES.to_string(), edit(source, &base))];
    let padre = re(r"(\bs32\s+pad\[)(\d+)\]");
    if let Some(size) = padre.search(&clean[..part.end.min(clean.len())], part.opening) {
        let n = py_int(group(clean, &size, 2), 10)?;
        let mut cands: BTreeSet<i128> = [n - 2, n.div_euclid(2)].into_iter().collect();
        cands.remove(&0);
        cands.remove(&n);
        for words in cands {
            if words > 0 {
                let mut e = base.clone();
                e.push((size[4].unwrap(), size[5].unwrap(), cs(&words.to_string())));
                out.push((COPIES.to_string(), edit(source, &e)));
            }
        }
    }
    Some(out)
}

/// `variants(source, name)`; `None`: Python would raise (see the module doc).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out = while_repairs(source, &part);
    out.extend(copies(source, name, &part)?);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "row_loop_param_copies.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])),
        }),
        _ => None,
    }
}
