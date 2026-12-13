//! symbol_run_pointer.py: a run of statements that reach one symbol by its address, read through a pointer set just
//! before the run. `variants(source, name)`.
use super::cs;
use super::integer_repair_support::{view, View, IDENT};
use super::pattern_repairs::{finditer, group, re, slice, slice_from, span};
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "symbol_run_pointer";
const LIMIT: usize = 12;

type Run = (Text, usize, usize, Vec<(usize, usize)>);

/// `_statements(clean, opening, end)`: runs of neighbouring simple statements, each a list of `(start, end)`.
fn statements(clean: &[char], opening: usize, end: usize) -> Vec<Vec<(usize, usize)>> {
    let control = re(r"\b(?:if|else|for|while|do|switch|case|default|return|break|continue|goto)\b");
    let labels_re = re(&format!(r"\s*(?:(?:case\b[^:;?]*|default|{IDENT})\s*:(?!:)\s*)*"));
    let (mut blocks, mut run, mut start, mut depth) = (vec![], vec![], opening + 1, 0i64);
    for index in opening + 1..end.min(clean.len()) {
        let c = clean[index];
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth != 0 || !matches!(c, ';' | '{' | '}') {
            continue;
        }
        let text = slice(clean, start, index + 1);
        let labels = labels_re.match_at(text, 0).map_or(0, |m| m[1].unwrap());
        if !super::pattern_repairs::lstrip(&text[..labels]).is_empty() {
            blocks.push(std::mem::take(&mut run));
        }
        if c == ';' && control.search(&text[labels..], 0).is_none() {
            run.push((start + labels, index + 1));
        } else {
            blocks.push(std::mem::take(&mut run));
        }
        start = index + 1;
    }
    blocks.push(run);
    blocks
}

/// `_runs(part)`.
fn runs(part: &View) -> Vec<Run> {
    let usage = re(&format!(r"(?:\bM2C_FIELD\s*\(\s*|\*\s*\)\s*)((?&)\s*({IDENT}))\b(?!\s*(?:\[|\.|->))"));
    let mut result = vec![];
    for block in statements(&part.clean, part.opening, part.end) {
        // symbol -> (number -> spans), both in insertion order
        let mut found: Vec<(Text, Vec<(usize, Vec<(usize, usize)>)>)> = vec![];
        for (number, &(start, end)) in block.iter().enumerate() {
            for u in finditer(&usage, &part.clean, start, end) {
                let sym = group(&part.clean, &u, 2).to_vec();
                let sp = span(&u, 1);
                let entry = match found.iter().position(|(s, _)| *s == sym) {
                    Some(k) => k,
                    None => {
                        found.push((sym, vec![]));
                        found.len() - 1
                    }
                };
                let uses = &mut found[entry].1;
                match uses.iter_mut().find(|(n, _)| *n == number) {
                    Some((_, v)) => v.push(sp),
                    None => uses.push((number, vec![sp])),
                }
            }
        }
        for (symbol, uses) in &found {
            let numbers: Vec<usize> = uses.iter().map(|(n, _)| *n).collect(); // inserted ascending
            let mut first = 0;
            for index in 1..=numbers.len() {
                if index < numbers.len() && numbers[index] == numbers[index - 1] + 1 {
                    continue;
                }
                let grp = &numbers[first..index];
                first = index;
                if grp.len() > 1 {
                    let spans = grp.iter().flat_map(|n| uses.iter().find(|(m, _)| m == n).unwrap().1.clone()).collect();
                    result.push((symbol.clone(), block[grp[0]].0, block[*grp.last().unwrap()].1, spans));
                }
            }
        }
    }
    result
}

/// `_text(source, symbol, start, end, spans)`.
fn run_text(source: &[char], symbol: &[char], start: usize, end: usize, spans: &[(usize, usize)]) -> Text {
    let mut local = cs("__run_");
    local.extend_from_slice(symbol);
    let mut body = slice(source, start, end).to_vec();
    let mut sorted = spans.to_vec();
    sorted.sort();
    for &(a, b) in sorted.iter().rev() {
        let mut nb = body[..(a - start).min(body.len())].to_vec();
        nb.extend_from_slice(&local);
        nb.extend_from_slice(slice_from(&body, b - start));
        body = nb;
    }
    let line = source[..start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent: Text = slice_from(source, line).iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
    let mut b2 = vec![];
    for &c in &body {
        b2.push(c);
        if c == '\n' {
            b2.extend(cs("    "));
        }
    }
    let mut out = cs("{\n");
    out.extend_from_slice(&indent);
    out.extend(cs("    s8 *"));
    out.extend_from_slice(&local);
    out.extend(cs(" = (s8 *) &"));
    out.extend_from_slice(symbol);
    out.extend(cs(";\n"));
    out.extend_from_slice(&indent);
    out.extend(cs("    "));
    out.extend(b2);
    out.push('\n');
    out.extend_from_slice(&indent);
    out.push('}');
    out
}

/// `_apply(source, runs)`: the source with these runs wrapped; a run overlapping a later one already taken is left out.
fn apply(source: &[char], runs: &[&Run]) -> Text {
    let mut source = source.to_vec();
    let mut limit = source.len();
    let mut order: Vec<&&Run> = runs.iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1));
    for r in order {
        let (symbol, start, end, spans) = &**r;
        if *end <= limit {
            let mut t = slice(&source, 0, *start).to_vec();
            t.extend(run_text(&source, symbol, *start, *end, spans));
            t.extend_from_slice(slice_from(&source, *end));
            source = t;
            limit = *start;
        }
    }
    source
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re(r"\b__run_").search(&part.clean, 0).is_some() {
        return vec![];
    }
    let all = runs(&part);
    let mut by_start: Vec<&Run> = all.iter().collect();
    by_start.sort_by(|a, b| b.1.cmp(&a.1));
    let mut out: Vec<(Text, Text)> = by_start.iter().take(LIMIT).map(|r| (cs(FAMILY), apply(source, &[*r]))).collect();
    if all.len() > 1 {
        let refs: Vec<&Run> = all.iter().collect();
        out.push((cs(FAMILY), apply(source, &refs)));
    }
    let _ = py_isspace;
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "symbol_run_pointer.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
