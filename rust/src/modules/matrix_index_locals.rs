//! matrix_index_locals.py: the two loaded indexes of a table read, held in `s32` locals on the lines before it.
//! `variants(source, name, header)` answers every case itself.
use super::csource::strip;
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{close, finditer, re, re_m, rstrip, slice, span, Edit};
use super::wave3_m_util::fullmatch;
use super::cs;
use crate::scan::py_isspace;

type Text = Vec<char>;
type Span = (usize, usize);

const FAMILY: &str = "matrix_index_locals";
const LIMIT: usize = 8;
const ROW: &str = "__repair_row";
const COL: &str = "__repair_col";

fn trim(text: &[char], mut first: usize, mut last: usize) -> Span {
    while first < last && py_isspace(text[first]) { first += 1; }
    while last > first && py_isspace(text[last - 1]) { last -= 1; }
    (first, last)
}

/// `_unwrapped(text, first, last)`: the span without the parentheses around the whole of it.
fn unwrapped(text: &[char], first: usize, last: usize) -> Span {
    let (mut first, mut last) = trim(text, first, last);
    while first < last && text[first] == '(' && close(text, first, '(', ')') == Some(last) {
        let t = trim(text, first + 1, last - 1);
        first = t.0;
        last = t.1;
    }
    (first, last)
}

/// `_terms(text, first, last, operator)`.
fn terms(text: &[char], first: usize, last: usize, operator: char) -> Vec<Span> {
    let tail = re(r"[\w\)\]]\s*$");
    let (mut depth, mut start, mut spans) = (0i64, first, vec![]);
    for at in first..last {
        let c = text[at];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == operator && depth == 0 && at > start && !strip(slice(text, start, at)).is_empty() {
            if operator == '*' && tail.search(slice(text, start, at), 0).is_none() { continue }
            spans.push((start, at));
            start = at + 1;
        }
    }
    spans.push((start, last));
    spans
}

/// `_subscripts(text)`: (row span, column span) of every `a[row][column]`.
fn subscripts(text: &[char]) -> Vec<(Span, Span)> {
    let mut out = vec![];
    for base in re(r"(?<![\w.>\]])[A-Za-z_]\w*\s*(?=\[)").find_all(text) {
        let (mut spans, mut at) = (vec![], base[1].unwrap());
        while at < text.len() && text[at] == '[' {
            let Some(end) = close(text, at, '[', ']').filter(|&e| e != 0) else { break };
            spans.push((at + 1, end - 1));
            at = end;
            while at < text.len() && (text[at] == ' ' || text[at] == '\t') { at += 1; }
        }
        if spans.len() == 2 { out.push((spans[0], spans[1])); }
    }
    out
}

/// `_pointers(text)`: (row span, column span) of every `*(((row * K) + table) + column)`.
fn pointers(text: &[char]) -> Vec<(Span, Span)> {
    let mut out = vec![];
    for star in re(r"(?<![\w\)\]])\*\s*(?=\()").find_all(text) {
        let opening = star[1].unwrap();
        let Some(end) = close(text, opening, '(', ')').filter(|&e| e != 0) else { continue };
        let u = unwrapped(text, opening, end);
        let outer = terms(text, u.0, u.1, '+');
        if outer.len() != 2 { continue }
        for (address, column) in [(outer[0], outer[1]), (outer[1], outer[0])] {
            let a = unwrapped(text, address.0, address.1);
            let inner = terms(text, a.0, a.1, '+');
            if inner.len() != 2 { continue }
            for scaled in inner {
                let s = unwrapped(text, scaled.0, scaled.1);
                let factors = terms(text, s.0, s.1, '*');
                if factors.len() == 2
                    && fullmatch(&[&cs(r"\s*(?:0[xX][0-9a-fA-F]+|\d+)\s*")], 0, slice(text, factors[1].0, factors[1].1)).is_some()
                {
                    out.push((unwrapped(text, factors[0].0, factors[0].1), unwrapped(text, column.0, column.1)));
                }
            }
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char], _header: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let has = |needle: &str| { let n = cs(needle); source.windows(n.len()).any(|w| w == &n[..]) };
    if has(ROW) || has(COL) { return vec![] }
    let clean = &part.clean;
    let (low, high) = (part.opening + 1, part.end);
    let statement = re_m(r"^[ \t]*([^\s;{}][^;{}=\n()]*=(?!=)[^;{}]*;)");
    let call = re(r"(?<![\w)\]])\b(?!sizeof\b)[A-Za-z_]\w*\s*\(|[\]\)]\s*\(\s*[\w*&]*\s*\)\s*\(");
    let effect = re(r"\+\+|--|\?|&&|\|\||(?<![=!<>])=(?!=)");
    let load = re(r"\[|->|(?<![\w\s.])\.(?=[A-Za-z_])|(?<=[\w\]\)])\.(?=[A-Za-z_])|(?:^|[(+\-,])\s*\*");
    let mut children: Vec<(Text, Text)> = vec![];
    for m in finditer(&statement, clean, low, high) {
        let (start, stop) = span(&m, 1);
        if !matches!(rstrip(&clean[..start]).last(), Some(';') | Some('{') | Some('}')) { continue }
        let text = &clean[start..stop];
        let left = text.iter().position(|&c| c == '=').unwrap() + 1;
        if call.search(text, 0).is_some() || effect.search(text, left).is_some() { continue }
        let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
        let indent: Text = source[line..start].to_vec();
        let mut pairs = subscripts(text);
        pairs.extend(pointers(text));
        for (row, column) in pairs {
            if row.0 < left || !(load.search(slice(text, row.0, row.1), 0).is_some() && load.search(slice(text, column.0, column.1), 0).is_some()) { continue }
            let row_load = strip(slice(source, start + row.0, start + row.1)).to_vec();
            let col_load = strip(slice(source, start + column.0, start + column.1)).to_vec();
            for order in [[COL, ROW], [ROW, COL]] {
                let mut lines: Text = vec![];
                for local in order {
                    lines.extend(cs(local));
                    lines.extend(cs(" = "));
                    lines.extend_from_slice(if local == ROW { &row_load } else { &col_load });
                    lines.extend(cs(";\n"));
                    lines.extend_from_slice(&indent);
                }
                let changes: Vec<Edit> = vec![
                    (start, start, lines),
                    (start + row.0, start + row.1, cs(ROW)),
                    (start + column.0, start + column.1, cs(COL)),
                    (low, low, cs(&format!("\n  s32 {ROW};\n  s32 {COL};"))),
                ];
                children.push((cs(FAMILY), edit(source, &changes)));
            }
        }
    }
    children.truncate(LIMIT);
    children
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "matrix_index_locals.variants" => {
            let header = a.get(2).map_or(vec![], |x| text(x));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
