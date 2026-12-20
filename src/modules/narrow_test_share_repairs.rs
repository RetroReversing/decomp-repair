//! narrow_test_share_repairs.py: a signed narrow cast of one variable tested twice, computed once in a local.
//! Complete for every argument (the typed `statement_start_before` kernel answers as the pure-Python loop ported here).
use super::pattern_repairs::blank_tail;
use super::cs;
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, re, re_m, Edit};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "narrow_test_share";
const LIMIT: usize = 6;
const FRESH: &str = "__repair_narrow";

fn t(x: &[char]) -> String { x.iter().collect() }
fn has(p: &str, x: &[char]) -> bool { re(p).search(x, 0).is_some() }
fn contains(hay: &[char], needle: &str) -> bool { super::pattern_repairs::contains(hay, needle) }

/// `_leading_declarations_end(clean, opening, end)`.
fn leading_declarations_end(clean: &[char], opening: usize, end: usize) -> usize {
    let declaration = re(&format!(
        r"\s*(?:typedef\s+)?(?:(?:(?:struct|union)\s*{IDENT}?\s*\{{[^{{}}]*\}}\s*{IDENT}?)|(?:(?:unsigned|signed|const|register|volatile|struct|union)\s+)*{IDENT}(?:\s+{IDENT})?[\s*]+{IDENT}(?:\s*\[[^\]]*\])*(?:\s*=[^;{{}}]*)?)\s*;"
    ));
    let control = re(r"\s*(?:return|goto|break|continue|case|default|else|do|if|while|for|switch)\b");
    let clipped = &clean[..end.min(clean.len())];
    let mut cursor = opening + 1;
    loop {
        let Some(m) = declaration.match_at(clipped, cursor) else { return cursor };
        if control.match_at(&clipped[m[0].unwrap()..m[1].unwrap()], 0).is_some() { return cursor }
        cursor = m[1].unwrap();
    }
}

/// `_python_statement_start(clean, position, floor)`.
fn statement_start(clean: &[char], position: usize, floor: usize) -> usize {
    let mut depth = 0i64;
    let mut index = position;
    while index > floor + 1 {
        index -= 1;
        match clean[index] {
            ')' => depth += 1,
            '(' => depth -= 1,
            c if depth <= 0 && ";{}".contains(c) => return index + 1,
            _ => {}
        }
    }
    floor + 1
}

/// `_same_block(clean, first, second)`.
fn same_block(clean: &[char], first: usize, second: usize) -> bool {
    let mut depth = 0i64;
    for &c in &clean[first..second] {
        if c == '{' { depth += 1 } else if c == '}' {
            depth -= 1;
            if depth < 0 { return false }
        }
    }
    true
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() { return vec![] }
    let clean = &part.clean;
    if contains(source, FRESH) { return vec![] }
    let top = leading_declarations_end(clean, part.opening, part.end);
    let cast = re(&format!(r"\(\s*(s8|s16|signed\s+char|signed\s+short|char|short)\s*\)\s*({IDENT})\b(?!\s*[\[(.]|\s*->)"));
    let reads = finditer(&cast, clean, top, part.end);
    let ws = re(r"\s+");
    let norm = |x: &[char]| -> Text { super::wave3_m_util::sub(&ws, &cs(" "), x, 0) };
    let g = |m: &[Option<usize>], n: usize| -> Text { clean[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].to_vec() };
    let mut result: Vec<(Text, Text)> = vec![];
    for (index, first) in reads.iter().enumerate() {
        for second in &reads[index + 1..] {
            if (g(first, 2), norm(&g(first, 1))) != (g(second, 2), norm(&g(second, 1))) { continue }
            let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
            let (ss, se) = (second[0].unwrap(), second[1].unwrap());
            let between = &clean[fe..ss];
            let variable = t(&g(first, 2));
            if has(&format!(r"(?<![\w.>]){variable}\s*(?:[-+*/&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{variable}\b|\b{variable}\s*(?:\+\+|--)|(?&)\s*{variable}\b"), between)
                || has(&format!(r"\b(?:goto|return|case|default)\b|(?<![\w.>?:]){IDENT}\s*:(?!:)"), between)
                || !same_block(clean, fs, ss)
            { continue }
            let mut start = statement_start(clean, fs, part.opening);
            while start < clean.len() && py_isspace(clean[start]) { start += 1 }
            let indent = {
                let head = &clean[..start];
                let m = blank_tail(head);
                head[m[0].unwrap()..m[1].unwrap()].to_vec()
            };
            let local = format!("{FRESH}_{variable}");
            if contains(source, &local) { continue }
            let mut assign = cs(&format!("{local} = "));
            assign.extend_from_slice(&clean[fs..fe]);
            assign.extend(cs(";\n"));
            assign.extend_from_slice(&indent);
            let edits: Vec<Edit> = vec![
                (fs, fe, cs(&local)),
                (ss, se, cs(&local)),
                (start, start, assign),
                (top, top, cs(&format!("\n  s32 {local};"))),
            ];
            result.push((cs(FAMILY), edit(source, &edits)));
            break;
        }
        if result.len() >= LIMIT { break }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "narrow_test_share_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, x)| tuple(&[s(f), s(x)]))),
        _ => None,
    }
}
