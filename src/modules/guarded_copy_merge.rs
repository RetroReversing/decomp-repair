//! guarded_copy_merge.py: the second pointer a draft copies a guarded call result into, written as the first one again.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, span, Edit};
use super::cs;
use crate::scan::py_isspace;

const FAMILY: &str = "guarded_copy_merge";
const LIMIT: usize = 4;

type Text = Vec<char>;

/// `_declaration(clean, opening, name)`: the single `T *name;` declaration line after `opening`, as
/// `(start, end, type)` offsets in `clean`.
fn declaration(clean: &[char], opening: usize, name: &[char]) -> Option<(usize, usize, Text)> {
    let tail = slice_from(clean, opening);
    let n: String = name.iter().collect();
    let found = re(&format!(r"(?m)^[ \t]*([A-Za-z_][\w \t]*?[ \t]*\*+)[ \t]*{n}[ \t]*;[ \t]*\n?")).find_all(tail);
    if found.len() != 1 {
        return None;
    }
    let m = &found[0];
    Some((opening + m[0].unwrap(), opening + m[1].unwrap(), group(tail, m, 1).to_vec()))
}

/// `_line(source, start, end)`: the whole line of a statement that has one to itself, else the statement.
fn line(source: &[char], start: usize, end: usize) -> (usize, usize) {
    let head = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    if !slice(source, head, start).iter().all(|&c| py_isspace(c)) || source.get(end) != Some(&'\n') {
        return (start, end);
    }
    (head, end + 1)
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

fn find_sub_last(t: &[char], needle: &[char]) -> usize {
    (0..=t.len() - needle.len()).rev().find(|&i| &t[i..i + needle.len()] == needle).unwrap()
}

/// `variants(source, name)`: `(family, text)` pairs; `None` keeps the Python (`rindex` raising).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let (clean, opening) = (&part.clean, part.opening);
    let last = slice(clean, opening, part.end).iter().rposition(|&c| c == '}').map(|p| p + opening)?;
    let mut out: Vec<(String, Text)> = vec![];
    let guard_re = re(&format!(r"\bif\s*\(\s*({IDENT})\s*(?:!=\s*(?:NULL|0)\s*)?\)\s*\{{"));
    let copy_re = re(&format!(r"\s*({IDENT})\s*=\s*({IDENT})\s*;"));
    for guard in finditer(&guard_re, clean, opening, last) {
        let (gs, ge) = (guard[0].unwrap(), guard[1].unwrap());
        let origin = group(clean, &guard, 1).to_vec();
        let Some(copy) = copy_re.match_at(clean, ge) else { continue };
        let (cs_, ce) = (copy[0].unwrap(), copy[1].unwrap());
        if group(clean, &copy, 2) != &origin[..] || group(clean, &copy, 1) == &origin[..] {
            continue;
        }
        let other = group(clean, &copy, 1).to_vec();
        let Some(end) = close(clean, ge - 1, '{', '}') else { continue };
        let Some(declared) = declaration(clean, opening, &origin) else { continue };
        let Some(second) = declaration(clean, opening, &other) else { continue };
        if squash(&declared.2) != squash(&second.2) {
            continue;
        }
        let o: String = origin.iter().collect();
        let t: String = other.iter().collect();
        let inner = slice(clean, opening, last);
        if [&o, &t].iter().any(|local| re(&format!(r"(?&)\s*{local}\b")).search(inner, 0).is_some()) {
            continue;
        }
        let kill = re(&format!(r"\s*{o}\s*=\s*(?:NULL|0)\s*;")).match_at(clean, ce);
        let body_start = kill.as_ref().map_or(ce, |k| k[1].unwrap());
        let mention = re(&format!(r"(?<![\w.])(?<!->){t}\b"));
        let declaration_end = second.1;
        if mention.search(slice(clean, declaration_end, gs), 0).is_some() || mention.search(slice(clean, end, last), 0).is_some() {
            continue;
        }
        // P is only the value tested and copied: set just before the guard, and named nowhere else.
        let Some(assigned) = re(&format!(r"(?<![\w.>]){o}\s*=(?!=)\s*[^;{{}}]+;\s*$")).search(slice(clean, opening, gs), 0) else { continue };
        let mut known = vec![
            declared.0 + find_sub_last(slice(clean, declared.0, declared.1), &origin),
            opening + assigned[0].unwrap(),
            span(&guard, 1).0,
            span(&copy, 2).0,
        ];
        if let Some(k) = &kill {
            let ktext = slice(clean, k[0].unwrap(), k[1].unwrap());
            known.push(k[0].unwrap() + (0..ktext.len()).find(|&i| ktext[i..].starts_with(&origin)).unwrap());
        }
        let use_re = re(&format!(r"(?<![\w.])(?<!->){o}\b"));
        if finditer(&use_re, clean, opening, last).iter().any(|u| !known.contains(&u[0].unwrap())) {
            continue;
        }
        let mut edits: Vec<Edit> = vec![(second.0, declaration_end, vec![])];
        let ctext = slice(clean, cs_, ce);
        let lead = cs_ + (ctext.len() - super::pattern_repairs::lstrip(ctext).len());
        let (a, b) = line(source, lead, ce);
        edits.push((a, b, vec![]));
        if let Some(k) = &kill {
            let ktext = slice(clean, k[0].unwrap(), k[1].unwrap());
            let lead = k[0].unwrap() + (ktext.len() - super::pattern_repairs::lstrip(ktext).len());
            let (a, b) = line(source, lead, k[1].unwrap());
            edits.push((a, b, vec![]));
        }
        for u in finditer(&mention, clean, body_start, end) {
            edits.push((u[0].unwrap(), u[1].unwrap(), origin.clone()));
        }
        out.push((FAMILY.into(), edit(source, &edits)));
        if out.len() >= LIMIT {
            break;
        }
    }
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guarded_copy_merge.variants" => Some(
            variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
        ),
        _ => None,
    }
}
