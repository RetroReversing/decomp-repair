//! repeated_element_pointer.py: a table element indexed again in each of a run of statements, read through one
//! pointer local. `None` ("keep the Python"): the function has no newline after its opening brace (Python's
//! `source.index('\n', ...)` raises).
use super::csource::{blank, splitlines_keep};
use super::integer_repair_support::{address_taken, edit, view, View, IDENT};
use super::pattern_repairs::{finditer, re, re_m, slice, slice_from};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

const FAMILY: &str = "repeated_element_pointer";
const LIMIT: usize = 8;

type Text = Vec<char>;

fn replace(t: &[char], needle: &[char], repl: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if !needle.is_empty() && t[i..].starts_with(needle) {
            out.extend_from_slice(repl);
            i += needle.len();
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

fn text_of(t: &[char]) -> String {
    t.iter().collect()
}

/// `_element_type(text, array)`.
fn element_type(text: &[char], array: &[char]) -> Option<Text> {
    let rx = re(&format!(
        r"\bextern\s+((?:(?:unsigned|signed|struct|const)\s+)*{IDENT}(?:\s*\*)*)\s*\b{}\s*\[[^\]\[]*\]\s*;",
        text_of(&escape(array))
    ));
    let hit = rx.search(text, 0)?;
    let t = &text[hit[2].unwrap()..hit[3].unwrap()];
    let words: Vec<&[char]> = t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    Some(words.join(&' '))
}

/// `_closing(line, opening)`.
fn closing(line: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    for (k, &c) in line[opening..].iter().enumerate() {
        if c == '[' {
            depth += 1;
        } else if c == ']' {
            depth -= 1;
        } else {
            continue;
        }
        if depth == 0 {
            return Some(opening + k);
        }
    }
    None
}

/// `_elements(line)`: `(array, text)` of each `NAME[index]` a member is read from.
fn elements(line: &[char]) -> Vec<(Text, Text)> {
    let element = re(&format!(r"(?<![\w.>])(?P<array>{IDENT})\s*\["));
    let dot = re(r"\s*\.");
    let mut out = vec![];
    for hit in element.find_all(line) {
        let Some(end) = closing(line, hit[1].unwrap() - 1) else { continue };
        if dot.match_at(slice_from(line, end + 1), 0).is_some() {
            out.push((line[hit[2].unwrap()..hit[3].unwrap()].to_vec(), line[hit[0].unwrap()..end + 1].to_vec()));
        }
    }
    out
}

fn owned_locals(part: &View, header_names: &BTreeSet<Text>) -> BTreeSet<Text> {
    let rx = re(&format!(r"\b{IDENT}[ \t*]+({IDENT})\s*(?=[;,=)])"));
    let mut out = BTreeSet::new();
    for m in rx.find_all(slice(&part.source, 0, part.end)) {
        let n = part.source[m[2].unwrap()..m[3].unwrap()].to_vec();
        if !header_names.contains(&n) && !address_taken(part.body(), &n) {
            out.insert(n);
        }
    }
    out
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if re_m(r"\b(?:asm|__asm__|volatile|goto)\b|^\s*#").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend_from_slice(source);
    if re(r"\belement\b").search(part.body(), 0).is_some() {
        return Some(vec![]);
    }
    let lines = splitlines_keep(slice(&part.clean, 0, part.end));
    let mut starts = vec![];
    let mut at = 0;
    for line in &lines {
        starts.push(at);
        at += line.len();
    }
    let extern_rx = re(&format!(r"\bextern\b[^;(]*?\b({IDENT})\s*(?:\[[^;]*)?;"));
    let globals: BTreeSet<Text> = extern_rx.find_all(&context).iter().map(|m| context[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    let owned = owned_locals(&part, &globals);
    let first = starts.iter().position(|&s| s > part.opening).unwrap_or(lines.len());
    let plain_rx = re(&format!(r"^\s*(?P<target>{IDENT})\s*(?:[-+*/|&^]|<<|>>)?=(?!=)[^;]*;\s*$"));
    let target_g = plain_rx.names["target"];
    let statement_rx = re(r"^\s*[^;{}]*=(?!=)[^;{}]*;\s*$");
    let member_rx = re(r"\s*[^=]*(?:->|\.)\w+\s*[-+*/|&^]?=");
    let unsafe_rx = re(&format!(r"\+\+|--|\b(?!(?:sizeof|return)\b){IDENT}\s*\("));
    let names_rx = re(&format!(r"(?<![\w.>])({IDENT})"));
    let index_bad = re(r"->|[.\[*]");
    let indent_rx = re(r"[ \t]*");
    let (mut out, mut done): (Vec<(Text, Text)>, BTreeSet<(usize, Text)>) = (vec![], BTreeSet::new());
    let mut i = first;
    while i < lines.len() {
        for (array, text) in elements(lines[i]) {
            if done.contains(&(i, text.clone())) {
                continue;
            }
            let Some(kind) = element_type(&context, &array) else { continue };
            let open = text.iter().position(|&c| c == '[').unwrap();
            let index = &text[open + 1..text.len() - 1];
            let names: BTreeSet<Text> = names_rx.find_all(index).iter().map(|m| index[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
            let private = names.is_subset(&owned) && index_bad.search(index, 0).is_none();
            let mut end = i;
            while end < lines.len() && super::pattern_repairs::find_text(lines[end], &text, 0).is_some() {
                let line = lines[end];
                let plain = plain_rx.match_at(line, 0);
                let member_store = private && statement_rx.match_at(line, 0).is_some() && member_rx.match_at(line, 0).is_some();
                let plain_ok = match &plain {
                    Some(m) => !names.contains(&line[m[2 * target_g].unwrap()..m[2 * target_g + 1].unwrap()].to_vec()),
                    None => false,
                };
                if unsafe_rx.search(line, 0).is_some() || !(plain_ok || member_store) {
                    break;
                }
                done.insert((end, text.clone()));
                end += 1;
            }
            if end - i < 2 || unsafe_rx.search(index, 0).is_some() {
                continue;
            }
            let begin = starts[i];
            let stop = starts[end - 1] + lines[end - 1].len();
            let m = indent_rx.match_at(slice_from(source, begin), 0).unwrap();
            let indent: Text = source[begin..begin + m[1].unwrap()].to_vec();
            let run = replace(slice(source, begin, stop), &text, &cs("(*element)"));
            let run = replace(&run, &cs("(*element)."), &cs("element->"));
            let mut body = vec![];
            for line in splitlines_keep(&run) {
                body.extend(cs("    "));
                body.extend_from_slice(line);
            }
            let mut first_text = indent.clone();
            first_text.extend(cs("{\n"));
            first_text.extend_from_slice(&indent);
            first_text.extend(cs("    "));
            first_text.extend_from_slice(&kind);
            first_text.extend(cs(" *element = &"));
            first_text.extend_from_slice(&text);
            first_text.extend(cs(";\n\n"));
            first_text.extend(body);
            first_text.extend_from_slice(&indent);
            first_text.extend(cs("}\n"));
            out.push((cs(FAMILY), edit(source, &[(begin, stop, first_text)])));
            let head = part.opening + source[part.opening..].iter().position(|&c| c == '\n')? + 1;
            let mut decl = cs("    ");
            decl.extend_from_slice(&kind);
            decl.extend(cs(" *element;\n"));
            let mut second = indent.clone();
            second.extend(cs("element = &"));
            second.extend_from_slice(&text);
            second.extend(cs(";\n"));
            second.extend(run);
            out.push((cs(FAMILY), edit(source, &[(head, head, decl), (begin, stop, second)])));
            if out.len() >= LIMIT {
                return Some(out);
            }
        }
        i += 1;
    }
    let _ = (blank, finditer);
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "repeated_element_pointer.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
