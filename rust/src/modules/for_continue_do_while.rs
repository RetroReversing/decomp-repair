//! for_continue_do_while.py: an outer `for` with `continue`s and a nested loop, written as a guarded `do`/`while`.
//! Complete for every argument (`header` is unused by the Python too).
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, lstrip, re, rstrip, slice, Edit};
use super::wave3_m_util::{grp, rfind_ch, strip};
use super::{cs, escape};

const FAMILY: &str = "for_continue_do_while";
const LIMIT: usize = 4;

fn nested_loop_ranges(clean: &[char], low: usize, high: usize) -> Vec<(usize, usize)> {
    let mut ranges = vec![];
    let pat = re(r"\b(?:for|while)\s*\(|\bdo\s*\{");
    let region = slice(clean, low, high);
    for hit in finditer(&pat, region, 0, region.len()) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let at = low + hs;
        let brace;
        if region[hs..he].starts_with(&['d', 'o']) {
            brace = low + he - 1;
        } else {
            let paren = low + he - 1;
            let Some(after) = close(clean, paren, '(', ')') else { continue };
            let rest = slice(clean, after, high);
            let stripped = lstrip(rest);
            if stripped.first() != Some(&'{') {
                // A `while (...)` that ends a do-while, or a one-statement body: the statement runs to its `;`.
                let end = (after..high.min(clean.len())).find(|&i| clean[i] == ';');
                if let Some(end) = end {
                    if stripped.first() != Some(&';') {
                        ranges.push((at, end + 1));
                    }
                }
                continue;
            }
            brace = after + (rest.len() - stripped.len());
        }
        if let Some(end) = close(clean, brace, '{', '}') {
            ranges.push((at, end));
        }
    }
    ranges
}

fn children(source: &[char], name: &[char]) -> Vec<(String, Vec<char>)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut result = vec![];
    let for_re = re(r"\bfor\s*\(");
    let ident_call = re(&format!(r"{IDENT}\s*\("));
    let ident = re(IDENT);
    for hit in finditer(&for_re, clean, part.opening + 1, part.end) {
        let hstart = hit[0].unwrap();
        let paren = hit[1].unwrap() - 1;
        let Some(after) = close(clean, paren, '(', ')') else { continue };
        let header = slice(clean, paren + 1, after - 1);
        let pieces: Vec<&[char]> = header.split(|&c| c == ';').collect();
        if pieces.len() != 3 {
            continue;
        }
        let (init, cond, step) = (strip(pieces[0]), strip(pieces[1]), strip(pieces[2]));
        let mut both = cond.to_vec();
        both.push(' ');
        both.extend_from_slice(step);
        if cond.is_empty() || step.is_empty() || ident_call.search(&both, 0).is_some() {
            continue;
        }
        let rest = slice(clean, after, part.end);
        if lstrip(rest).first() != Some(&'{') {
            continue;
        }
        let body_open = after + (rest.len() - lstrip(rest).len());
        let Some(body_close) = close(clean, body_open, '{', '}') else { continue };
        let nested = nested_loop_ranges(clean, body_open + 1, body_close - 1);
        if nested.is_empty() {
            continue;
        }
        let mut label = cs("next_");
        match ident.match_at(step, 0) {
            Some(m) => label.extend_from_slice(&step[..m[1].unwrap()]),
            None => label.extend(cs("step")),
        }
        let l: String = escape(&label).iter().collect();
        if re(&format!(r"\b{l}\b")).search(clean, 0).is_some() {
            continue;
        }
        let region = slice(clean, body_open, body_close);
        let cont = re(r"\bcontinue\s*;");
        let continues: Vec<(usize, usize)> = finditer(&cont, region, 0, region.len())
            .into_iter()
            .map(|m| (m[0].unwrap(), m[1].unwrap()))
            .filter(|&(s, _)| !nested.iter().any(|&(a, b)| a <= body_open + s && body_open + s < b))
            .collect();
        let line_start = rfind_ch(source, '\n', 0, hstart).map_or(0, |p| p + 1);
        let indent = &source[line_start..hstart];
        if !strip(indent).is_empty() {
            continue;
        }
        let mut body = slice(source, body_open + 1, body_close - 1).to_vec();
        let mut sorted = continues.clone();
        sorted.sort_by(|a, b| b.0.cmp(&a.0));
        for (s, e) in sorted {
            let mut nb = slice(&body, 0, s - 1).to_vec();
            nb.extend(cs("goto "));
            nb.extend_from_slice(&label);
            nb.push(';');
            nb.extend_from_slice(super::pattern_repairs::slice_from(&body, e - 1));
            body = nb;
        }
        let inner = rstrip(&body).to_vec();
        let cl_start = rfind_ch(source, '\n', 0, body_close - 1).map_or(0, |p| p + 1);
        let close_ws = slice(source, cl_start, body_close - 1);
        let mut text: Vec<char> = vec![];
        if !init.is_empty() {
            text.extend_from_slice(init);
            text.extend(cs(";\n"));
            text.extend_from_slice(indent);
        }
        let mut push = |s: &[char]| text.extend_from_slice(s);
        push(&cs("if ("));
        push(cond);
        push(&cs(")\n"));
        push(indent);
        push(&cs("{\n"));
        push(indent);
        push(&cs("do\n"));
        push(indent);
        push(&cs("{"));
        push(&inner);
        push(&cs("\n"));
        push(indent);
        push(&label);
        push(&cs(":\n"));
        push(indent);
        push(&cs("  "));
        push(step);
        push(&cs(";\n"));
        push(indent);
        push(&cs("}\n"));
        push(indent);
        push(&cs("while ("));
        push(cond);
        push(&cs(");\n"));
        push(indent);
        push(&cs("}"));
        if !strip(close_ws).is_empty() {
            continue;
        }
        let e: Edit = (hstart, body_close, text);
        result.push((FAMILY.to_string(), edit(source, &[e])));
        if result.len() >= LIMIT {
            break;
        }
    }
    let _ = grp;
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "for_continue_do_while.variants" => {
            Some(list(&children(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
