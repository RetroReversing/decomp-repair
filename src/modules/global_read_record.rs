//! global_read_record.py: a global only read (or plainly assigned) as a one-member record, and a loop-indexed array as records.
use super::jutil::*;
use super::{cs, csource, escape, rx};
use crate::pyre::{Regex, MULTILINE};

const FAMILY: &str = "global_read_record";
const ELEMENTS: &str = "array_element_record";
const LIMIT: usize = 8;
const TYPE: &str = r"(?:[su](?:8|16|32)|char|short|int|unsigned\s+(?:char|short|int)|signed\s+(?:char|short|int)|float|f32)";

fn usable(source: &[char], header: &[char], symbol: &[char], decl: (usize, usize)) -> bool {
    if !header.is_empty() && rx(&[&cs(r"\b"), symbol, &cs(r"\b")], 0).search(header, 0).is_some() {
        return false;
    }
    let rest = csource::blank(&join(&[&source[..decl.0], &source[decl.1..]]));
    rx(&[&cs(r"(?<![\w\]\)] )(?<![\w\]\)])&\s*"), symbol, &cs(r"\b")], 0).search(&rest, 0).is_none()
}

/// `_element_end`: past the subscript's closing bracket; None for a use that is not `T[i]` alone.
fn element_end(clean: &[char], end: usize) -> Option<usize> {
    let at = end;
    if at >= clean.len() || clean[at] != '[' {
        return None;
    }
    let mut depth = 0i64;
    for index in at..clean.len() {
        depth += (clean[index] == '[') as i64 - (clean[index] == ']') as i64;
        if depth == 0 {
            return if clean.get(index + 1) == Some(&'[') { None } else { Some(index + 1) };
        }
    }
    None
}

fn record(source: &[char], decl: (usize, usize), replacement: &[char], pattern: &Regex, elements: bool) -> Option<Vec<char>> {
    let tail = &source[decl.1..];
    let clean = csource::blank(tail);
    let mut pieces: Vec<char> = vec![];
    let mut any = false;
    let mut last = 0usize;
    for hit in pattern.find_all(&clean) {
        let e = hit[1].unwrap();
        let end = if elements { element_end(&clean, e)? } else { e };
        pieces.extend_from_slice(sl(tail, last, end));
        pieces.extend(cs(".value"));
        any = true;
        last = end;
    }
    if !any {
        return None;
    }
    Some(join(&[&source[..decl.0], replacement, &pieces, sl(tail, last, usize::MAX)]))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    if csource::find(source, name).is_none() {
        return vec![];
    }
    let scalar = rx(&[&cs(&format!(r"^extern[ \t]+(?P<type>{TYPE})[ \t]+(?P<name>[A-Za-z_]\w*)[ \t]*;"))], MULTILINE);
    let array = rx(&[&cs(&format!(r"^extern[ \t]+(?P<type>{TYPE})[ \t]+(?P<name>[A-Za-z_]\w*)[ \t]*\[[ \t]*\][ \t]*;"))], MULTILINE);
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for (family, re, suffix, elements) in [(FAMILY, &scalar, "", false), (ELEMENTS, &array, "[]", true)] {
        for found in re.find_all(source) {
            let symbol = named(re, source, &found, "name").unwrap();
            let decl = (found[0].unwrap(), found[1].unwrap());
            if !usable(source, header, symbol, decl) {
                continue;
            }
            let replacement = join(&[&cs("extern struct { "), named(re, source, &found, "type").unwrap(), &cs(" value; } "), symbol, &cs(suffix), &cs(";")]);
            let pattern = rx(&[&cs(r"\b"), &escape(symbol), &cs(r"\b(?![ \t]*\.)")], 0);
            if let Some(child) = record(source, decl, &replacement, &pattern, elements) {
                out.push((cs(family), child));
            }
            if out.iter().filter(|(f, _)| f == &cs(family)).count() >= LIMIT {
                break;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "global_read_record.variants" => Some(variants_out(Some(variants(&text(a[0]), &text(a[1]), &text(a[2]))))),
        _ => None,
    }
}
