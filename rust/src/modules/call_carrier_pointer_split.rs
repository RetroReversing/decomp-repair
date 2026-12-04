//! call_carrier_pointer_split.py: a reused pointer local and the stray trailing arguments m2c passes it as. Complete.
//! `_scan` kernels give the pure-Python answers, so the loops are written out.
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use std::collections::HashMap;

type Text = Vec<char>;

const FAMILY: &str = "call_carrier_pointer_split";
const DROP_FAMILY: &str = "call_carrier_argument_drop";
const SPLIT_FAMILY: &str = "call_carrier_pointer_reuse_split";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn word(t: &[char]) -> bool {
    t.iter().any(|&c| !crate::scan::py_isspace(c))
}

fn strip(t: &[char]) -> &[char] {
    super::csource::strip(t)
}

fn params(part: &View) -> Vec<Text> {
    let signature = &part.clean[..part.opening];
    let start = signature.iter().rposition(|&c| c == '(').map_or(0, |i| i + 1);
    let mut text = signature[start..].to_vec();
    text.push(')');
    re(&format!(r"({IDENT})\s*(?:,|\))")).find_all(&text).iter().map(|m| group(&text, m, 1).to_vec()).collect()
}

/// `_python_arguments(clean, start, end)`: absolute top-level argument spans.
fn arguments(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, start);
    for index in start..end {
        let c = clean[index];
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if word(slice(clean, begin, end)) {
        spans.push((begin, end));
    }
    spans
}

fn empty_prototype(part: &View, callee: &[char]) -> bool {
    let region = &part.clean[..part.opening];
    re_m(&format!(r"^[^\n;{{}}()]*\b{}\s*\(\s*\)\s*;", esc(callee))).search(region, 0).is_some()
}

fn stray_drops(part: &View, pointers: &[Text], params: &[Text]) -> Vec<Edit> {
    let clean = &part.clean;
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    let mut edits = vec![];
    for hit in finditer(&call, clean, part.opening + 1, part.end) {
        let callee = group(clean, &hit, 1);
        if ["if", "while", "for", "switch", "return", "sizeof"].iter().any(|k| callee == &cs(k)[..]) || !empty_prototype(part, callee) {
            continue;
        }
        let Some(end) = close(clean, hit[1].unwrap() - 1, '(', ')') else { continue };
        if end == 0 {
            continue;
        }
        let spans = arguments(clean, hit[1].unwrap(), end - 1);
        if spans.len() < 2 {
            continue;
        }
        let last = strip(slice(clean, spans[spans.len() - 1].0, spans[spans.len() - 1].1));
        if pointers.iter().any(|p| p == last) && !params.iter().any(|p| p == last) {
            edits.push((spans[spans.len() - 2].1, spans[spans.len() - 1].1, vec![]));
        }
    }
    edits
}

/// `_statements`: the plain `local = expr;` matches.
fn statements(part: &View, local: &[char]) -> Vec<Vec<Option<usize>>> {
    let clean = &part.clean;
    let pattern = re_m(&format!(r"^[ \t]*({})[ \t]*=(?!=)([^;{{}}]*);[ \t]*$", esc(local)));
    pattern.find_all(slice(clean, 0, part.end)).into_iter().filter(|h| h[0].unwrap() > part.opening).collect()
}

fn enclosing_block(part: &View, position: usize) -> (usize, usize) {
    let clean = &part.clean;
    let (mut depth, mut index) = (0i64, position);
    while index > part.opening {
        index -= 1;
        if clean[index] == '}' {
            depth += 1;
        } else if clean[index] == '{' {
            if depth == 0 {
                return (index, close(clean, index, '{', '}').unwrap_or(0));
            }
            depth -= 1;
        }
    }
    (part.opening, part.end)
}

fn mentions(local: &[char], text: &[char]) -> bool {
    re(&format!(r"(?<![\w.>]){}\b", esc(local))).search(text, 0).is_some()
}

struct Decl {
    indent: Text,
    kind: Text,
    stars: Text,
    end: usize,
}

fn splits(part: &View, pointers: &[Text], declarations: &HashMap<Text, Decl>) -> Vec<Vec<Edit>> {
    let clean = &part.clean;
    let mut result = vec![];
    for local in pointers {
        let sets = statements(part, local);
        for pair in sets.windows(2) {
            let (first, second) = (&pair[0], &pair[1]);
            let block = enclosing_block(part, second[0].unwrap());
            if enclosing_block(part, first[0].unwrap()) != block || block.1 == 0 {
                continue;
            }
            if mentions(local, group(clean, second, 2)) {
                continue;
            }
            let (span_start, span_end) = (second[0].unwrap(), block.1);
            let decl = &declarations[local];
            if mentions(local, slice(clean, span_end, part.end)) {
                continue;
            }
            if mentions(local, slice(clean, block.0.max(decl.end), first[0].unwrap())) {
                continue;
            }
            let mut fresh = local.clone();
            fresh.extend(cs("_b1"));
            while re(&format!(r"\b{}\b", esc(&fresh))).search(clean, 0).is_some() {
                fresh.push('_');
            }
            let region = slice(clean, span_start, span_end);
            let mut edits: Vec<Edit> = re(&format!(r"(?<![\w.>]){}\b", esc(local)))
                .find_all(region)
                .iter()
                .map(|m| (span_start + m[0].unwrap(), span_start + m[1].unwrap(), fresh.clone()))
                .collect();
            if edits.len() < 2 {
                continue;
            }
            let mut line = decl.indent.clone();
            line.extend(&decl.kind);
            line.extend(&decl.stars);
            line.extend(&fresh);
            line.extend(cs(";\n"));
            edits.push((decl.end, decl.end, line));
            result.push(edits);
            break;
        }
    }
    result
}

/// `variants(source, name)`: `[(family, new_source)]`, duplicates dropped in order.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:goto|switch|for|while|do|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let params = params(&part);
    let mut declarations: HashMap<Text, Decl> = HashMap::new();
    let mut pointers: Vec<Text> = vec![];
    let decl = re_m(&format!(r"^([ \t]*)((?:struct\s+|union\s+|unsigned\s+|signed\s+)?{IDENT})([ \t]*\*+[ \t]*)({IDENT})[ \t]*;[ \t]*\n"));
    for hit in finditer(&decl, clean, part.opening + 1, part.end) {
        let local = group(clean, &hit, 4).to_vec();
        if params.contains(&local) || declarations.contains_key(&local) {
            continue;
        }
        declarations.insert(
            local.clone(),
            Decl { indent: group(clean, &hit, 1).to_vec(), kind: group(clean, &hit, 2).to_vec(), stars: group(clean, &hit, 3).to_vec(), end: hit[1].unwrap() },
        );
        pointers.push(local);
    }
    if pointers.is_empty() {
        return vec![];
    }
    pointers.sort();
    let drops = stray_drops(&part, &pointers, &params);
    let splits = splits(&part, &pointers, &declarations);
    let mut out: Vec<(String, Text)> = vec![];
    if !drops.is_empty() && !splits.is_empty() {
        for split in &splits {
            let kept: Vec<Edit> = split.iter().filter(|e| !drops.iter().any(|(a, b, _)| *a <= e.0 && e.1 <= *b)).cloned().collect();
            let mut all = drops.clone();
            all.extend(kept);
            out.push((FAMILY.to_string(), edit(source, &all)));
        }
    }
    if !drops.is_empty() {
        out.push((DROP_FAMILY.to_string(), edit(source, &drops)));
    }
    for split in &splits {
        out.push((SPLIT_FAMILY.to_string(), edit(source, split)));
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_carrier_pointer_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
