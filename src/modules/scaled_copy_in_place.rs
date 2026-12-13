//! scaled_copy_in_place.py: a scaled copy of a local that nothing reads afterwards, written back into the local.
//! Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, group, re, rstrip, slice, slice_from, span, Edit};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "scaled_copy_in_place";
const LIMIT: usize = 4;
const ID: &str = r"[A-Za-z_]\w*";
const NUMBER: &str = r"(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_mentions(clean, name, start, end)`: spans relative to `start`.
fn mentions(clean: &[char], name: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.]){}\b", esc(name)))
        .find_all(slice(clean, start, end))
        .into_iter()
        .map(|m| (m[0].unwrap(), m[1].unwrap()))
        .collect()
}

/// `_plain_assignment(clean, start, end, at, name)`.
fn plain_assignment(clean: &[char], start: usize, end: usize, at: usize, name: &[char]) -> bool {
    re(r"\s*=(?!=)").match_at(slice(clean, at + name.len(), end), 0).is_some()
        && re(r"(?:->|\.|&|\*)\s*$").search(slice(clean, start, at), 0).is_none()
}

/// `_loops(clean, opening, position)`: `(open, close)` of every loop body that holds `position`, innermost last.
fn loops(clean: &[char], opening: usize, position: usize) -> Vec<(usize, usize)> {
    let mut stack: Vec<usize> = vec![];
    for index in opening..position.min(clean.len()) {
        if clean[index] == '{' {
            stack.push(index);
        } else if clean[index] == '}' {
            stack.pop();
        }
    }
    let tail = re(r"\b(?:while|for)\s*$");
    let mut found = vec![];
    for brace in stack {
        let head = rstrip(&clean[..brace]);
        let mut is_loop = head.ends_with(&['d', 'o']);
        if head.last() == Some(&')') {
            let mut depth = 0i64;
            for index in (0..head.len()).rev() {
                depth += (head[index] == ')') as i64;
                depth -= (head[index] == '(') as i64;
                if depth == 0 {
                    is_loop = tail.search(&head[..index], 0).is_some();
                    break;
                }
            }
        }
        if is_loop {
            if let Some(ending) = close(clean, brace, '{', '}') {
                if ending != 0 {
                    found.push((brace, ending));
                }
            }
        }
    }
    found
}

/// `_directly_in(clean, block, at)`.
fn directly_in(clean: &[char], block: (usize, usize), at: usize) -> bool {
    let mut depth = 0i64;
    for index in block.0 + 1..at {
        depth += (clean[index] == '{') as i64;
        depth -= (clean[index] == '}') as i64;
    }
    depth == 0
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let (clean, opening, end) = (&part.clean, part.opening, part.end);
    let function = slice(clean, opening, end);
    let scale = re(&format!(r"({ID})\s*=\s*({ID})\s*(\*|<<)\s*({NUMBER})\s*;"));
    let mut sites: Vec<(Vec<Option<usize>>, (usize, usize))> = vec![];
    for hit in finditer(&scale, clean, opening + 1, end) {
        let (t, x) = (group(clean, &hit, 1), group(clean, &hit, 2));
        if t == x {
            continue;
        }
        let decl = |n: &[char]| {
            re(&format!(
                r"(?m)^[ \t]*(?:register[ \t]+)?(?:unsigned[ \t]+|signed[ \t]+)?[A-Za-z_]\w*[ \t]+{}[ \t]*;[ \t]*\n",
                esc(n)
            ))
            .search(function, 0)
        };
        let (Some(dt), Some(_dx)) = (decl(t), decl(x)) else { continue };
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if re(&format!(r"(?&)\s*(?:{}|{})\b", esc(t), esc(x))).search(function, 0).is_some() {
            continue;
        }
        let assigned = re(&format!(r"(?<![\w.]){}\s*=(?!=)", esc(t))).find_all(function);
        if assigned.len() != 1 || opening + assigned[0][0].unwrap() != span(&hit, 1).0 {
            continue;
        }
        let dspan = (opening + dt[0].unwrap(), opening + dt[1].unwrap());
        if mentions(clean, t, opening, end).iter().any(|&(s, _)| {
            let a = opening + s;
            !(a >= he || a == span(&hit, 1).0 || (dspan.0 <= a && a < dspan.1))
        }) {
            continue;
        }
        if mentions(clean, x, he, end).iter().any(|&(s, _)| !plain_assignment(clean, he, end, he + s, x)) {
            continue;
        }
        let lps = loops(clean, opening, hs);
        let mut safe = true;
        for &block in &lps {
            let first = mentions(clean, x, block.0, block.1).first().copied();
            let ok = match first {
                None => false,
                Some((fs, _)) => {
                    let at = block.0 + fs;
                    plain_assignment(clean, block.0, block.1, at, x)
                        && lps.iter().any(|inner| block.0 <= inner.0 && inner.0 < at && at < inner.1 && directly_in(clean, *inner, at))
                }
            };
            if !ok {
                safe = false;
                break;
            }
        }
        if safe {
            sites.push((hit, dspan));
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    sites.truncate(LIMIT);
    let mut groups: Vec<Vec<&(Vec<Option<usize>>, (usize, usize))>> = vec![];
    if sites.len() > 1 {
        groups.push(sites.iter().collect());
    }
    for s in &sites {
        groups.push(vec![s]);
    }
    let mut out: Vec<Text> = vec![];
    for g in groups {
        let mut edits: Vec<Edit> = vec![];
        for (hit, decl) in g {
            let (t, x) = (group(clean, hit, 1), group(clean, hit, 2));
            let mut r: Text = x.to_vec();
            r.extend(cs(" = "));
            r.extend(x);
            r.push(' ');
            r.extend(group(clean, hit, 3));
            r.push(' ');
            r.extend(group(clean, hit, 4));
            r.push(';');
            edits.push((hit[0].unwrap(), hit[1].unwrap(), r));
            edits.push((decl.0, decl.1, vec![]));
            for (s, e) in mentions(clean, t, hit[1].unwrap(), end) {
                edits.push((hit[1].unwrap() + s, hit[1].unwrap() + e, x.to_vec()));
            }
        }
        let text = edit(source, &edits);
        if !out.contains(&text) {
            out.push(text);
        }
    }
    let _ = slice_from;
    out.into_iter().map(|t| (FAMILY.to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scaled_copy_in_place.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        _ => None,
    }
}
