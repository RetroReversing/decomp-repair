//! call_result_join_copy.py: a call's pointer result copied into a local of its own after the first join. Complete for
//! every argument. (`_params` and `_arguments` of call_carrier_pointer_split are copied: they are private there.)
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice, Edit};
use super::{cs, escape};
use crate::scan::py_isspace;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Span = (usize, usize);

const FAMILY: &str = "call_result_join_copy";
const DEREF_FAMILY: &str = "call_result_join_copy_deref";
const DROP_FAMILY: &str = "call_result_join_copy_drop";
const MAX_JOINS: usize = 3;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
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

fn arguments(clean: &[char], start: usize, end: usize) -> Vec<Span> {
    let (mut spans, mut depth, mut begin) = (vec![], 0i64, start);
    for index in start..end {
        let c = clean[index];
        depth += "([{".contains(c) as i64 - ")]}".contains(c) as i64;
        if c == ',' && depth == 0 {
            spans.push((begin, index));
            begin = index + 1;
        }
    }
    if !strip(slice(clean, begin, end)).is_empty() {
        spans.push((begin, end));
    }
    spans
}

pub fn skip(clean: &[char], mut index: usize) -> usize {
    while index < clean.len() && py_isspace(clean[index]) {
        index += 1;
    }
    index
}

fn is_if(clean: &[char], at: usize) -> Option<usize> {
    re(r"if\s*\(").match_at(clean, at).map(|m| m[1].unwrap())
}

pub fn statement_end(clean: &[char], index: usize, limit: usize) -> Option<usize> {
    if index >= limit {
        return None;
    }
    if let Some(after_if) = is_if(clean, index) {
        let after = close(clean, after_if - 1, '(', ')').filter(|&a| a != 0);
        let then_end = match after {
            Some(a) => statement_end(clean, skip(clean, a), limit),
            None => None,
        }?;
        if let Some(other) = re(r"else(?![\w])").match_at(clean, skip(clean, then_end)) {
            return statement_end(clean, skip(clean, other[1].unwrap()), limit);
        }
        return Some(then_end);
    }
    if clean[index] == '{' {
        return close(clean, index, '{', '}');
    }
    let mut depth = 0i64;
    for position in index..limit {
        let c = clean[position];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '{' || c == '}' {
            return None;
        } else if c == ';' && depth == 0 {
            return Some(position + 1);
        }
    }
    None
}

fn statements(clean: &[char], start: usize, end: usize) -> Option<Vec<Span>> {
    let mut spans = vec![];
    let mut index = skip(clean, start);
    while index < end {
        let stop = statement_end(clean, index, end)?;
        spans.push((index, stop));
        index = skip(clean, stop);
    }
    Some(spans)
}

pub fn blocks(clean: &[char], start: usize, end: usize) -> Vec<Vec<Span>> {
    let Some(spans) = statements(clean, start, end) else { return vec![] };
    let mut found = vec![spans.clone()];
    for &(first, last) in &spans {
        let mut position = first;
        loop {
            let Some(opening) = (position..last.min(clean.len())).find(|&i| clean[i] == '{') else { break };
            let closing = match close(clean, opening, '{', '}') {
                Some(c) if c != 0 && c <= last => c,
                _ => break,
            };
            found.extend(blocks(clean, opening + 1, closing - 1));
            position = closing;
        }
    }
    found
}

fn uses(text: &[char], local: &[char]) -> Vec<Vec<Option<usize>>> {
    re(&format!(r"(?<![\w.>]){}\b", esc(local))).find_all(text)
}

fn fresh(clean: &[char], local: &[char]) -> String {
    let mut name = format!("{}_copy", st(local));
    while re(&format!(r"\b{name}\b")).search(clean, 0).is_some() {
        name.push('_');
    }
    name
}

fn prototype(clean: &[char], part: &View, callee: &[char]) -> Option<Span> {
    let region = &clean[..part.opening];
    for hit in re_m(&format!(r"^[^\n;{{}}()]*\b{}\s*\(", esc(callee))).find_all(region) {
        let at = hit[1].unwrap();
        if let Some(end) = close(clean, at - 1, '(', ')').filter(|&e| e != 0) {
            if re(r"\s*;").match_at(slice(clean, end, end + 8), 0).is_some() {
                return Some((at, end - 1));
            }
        }
    }
    None
}

fn drops(clean: &[char], part: &View, ranges: &[Span], local: &[char]) -> Vec<Edit> {
    let mut edits: Vec<Edit> = vec![];
    let mut shrunk: BTreeSet<Text> = BTreeSet::new();
    let call = re(&format!(r"(?<![\w.>])({IDENT})\s*\("));
    for &(start, end) in ranges {
        let window = slice(clean, start, end);
        for hit in call.find_all(window) {
            let callee = group(window, &hit, 1).to_vec();
            if ["if", "while", "for", "switch", "return", "sizeof"].contains(&st(&callee).as_str()) {
                continue;
            }
            let opening = start + hit[1].unwrap() - 1;
            let Some(closing) = close(clean, opening, '(', ')').filter(|&c| c != 0) else { continue };
            let spans = arguments(clean, opening + 1, closing - 1);
            if spans.len() < 2 || strip(slice(clean, spans[spans.len() - 1].0, spans[spans.len() - 1].1)) != local {
                continue;
            }
            let Some(proto) = prototype(clean, part, &callee) else { continue };
            let declared = if !strip(slice(clean, proto.0, proto.1)).is_empty() { arguments(clean, proto.0, proto.1) } else { vec![] };
            if !declared.is_empty()
                && (declared.len() != spans.len() || declared.iter().any(|&(a, b)| slice(clean, a, b).iter().any(|c| *c == '(' || *c == ')')))
            {
                continue;
            }
            edits.push((spans[spans.len() - 2].1, spans[spans.len() - 1].1, vec![]));
            if !declared.is_empty() && !shrunk.contains(&callee) {
                shrunk.insert(callee);
                edits.push((declared[declared.len() - 2].1, declared[declared.len() - 1].1, vec![]));
            }
        }
    }
    edits
}

struct Pointer {
    indent: Text,
    kind: Text,
    stars: Text,
    end: usize,
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    if re_m(r"\b(?:goto|switch|for|while|do|asm|__asm__|setjmp|longjmp)\b|^\s*#").search(part.body(), 0).is_some() {
        return vec![];
    }
    let clean = &part.clean;
    let prm = params(&part);
    let mut pointers: Vec<(Text, Pointer)> = vec![];
    let decl = re_m(&format!(r"^([ \t]*)((?:struct\s+|union\s+|unsigned\s+|signed\s+)?{IDENT})([ \t]*\*+[ \t]*)({IDENT})[ \t]*;[ \t]*\n"));
    for hit in finditer(&decl, clean, part.opening + 1, part.end) {
        let local = group(clean, &hit, 4).to_vec();
        if !prm.contains(&local) && !pointers.iter().any(|(k, _)| *k == local) {
            pointers.push((
                local,
                Pointer { indent: group(clean, &hit, 1).to_vec(), kind: group(clean, &hit, 2).to_vec(), stars: group(clean, &hit, 3).to_vec(), end: hit[1].unwrap() },
            ));
        }
    }
    if pointers.is_empty() {
        return vec![];
    }
    let mut out: Vec<(String, Text)> = vec![];
    let Some(body_end) = (part.opening..part.end.min(clean.len())).rev().find(|&i| clean[i] == '}') else { return vec![] };
    let assign = re(&format!(r"(?s)\A[ \t\n]*({IDENT})[ \t]*=(?!=)([^;]*\([^;]*);\Z"));
    for spans in blocks(clean, part.opening + 1, body_end) {
        for (index, &(first, last)) in spans.iter().enumerate() {
            let Some(m) = assign.match_at(slice(clean, first, last), 0) else { continue };
            let local = group(slice(clean, first, last), &m, 1).to_vec();
            let Some((_, pointer)) = pointers.iter().find(|(k, _)| *k == local) else { continue };
            let writes = re(&format!(r"(?<![\w.>]){}\s*=(?!=)", esc(&local))).find_all(slice(clean, part.opening, part.end));
            if writes.len() != 1 {
                continue;
            }
            let block_end = spans[spans.len() - 1].1;
            if !uses(slice(clean, block_end, body_end), &local).is_empty() {
                continue;
            }
            let joins: Vec<Span> = spans[index + 1..].iter().copied().filter(|&(a, _)| is_if(clean, a).is_some()).collect();
            for &join in joins.iter().take(MAX_JOINS) {
                if uses(slice(clean, last, join.0), &local).is_empty() || uses(slice(clean, join.1, block_end), &local).is_empty() {
                    continue;
                }
                let copy = fresh(clean, &local);
                let window = slice(clean, join.1, block_end);
                let rest: Vec<Span> = uses(window, &local).iter().map(|u| (join.1 + u[0].unwrap(), join.1 + u[1].unwrap())).collect();
                let line = clean[..join.0.min(clean.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
                let lead: Text = if strip(slice(clean, line, join.0)).is_empty() { slice(clean, line, join.0).to_vec() } else { vec![] };
                let declare: Edit = (pointer.end, pointer.end, cs(&format!("{}{}{}{copy};\n", st(&pointer.indent), st(&pointer.kind), st(&pointer.stars))));
                let insert: Edit = (join.1, join.1, cs(&format!("\n{}{copy} = {};", st(&lead), st(&local))));
                let everything: Vec<Edit> = rest.iter().map(|&(a, b)| (a, b, cs(&copy))).collect();
                let arrow = re(r"\s*->");
                let members: Vec<Edit> = rest.iter().filter(|&&(_, b)| arrow.match_at(slice(clean, b, b + 4), 0).is_some()).map(|&(a, b)| (a, b, cs(&copy))).collect();
                let mut all = everything.clone();
                all.extend([declare.clone(), insert.clone()]);
                out.push((FAMILY.to_string(), edit(source, &all)));
                if !members.is_empty() && members.len() != rest.len() {
                    let mut e = members.clone();
                    e.extend([declare.clone(), insert.clone()]);
                    out.push((DEREF_FAMILY.to_string(), edit(source, &e)));
                }
                let dropped = drops(clean, &part, &[(join.1, block_end)], &local);
                if !dropped.is_empty() {
                    let kept: Vec<Edit> = everything.iter().filter(|e| !dropped.iter().any(|x| x.0 <= e.0 && e.1 <= x.1)).cloned().collect();
                    let mut e = dropped.clone();
                    e.extend(kept);
                    e.extend([declare.clone(), insert.clone()]);
                    out.push((DROP_FAMILY.to_string(), edit(source, &e)));
                }
            }
        }
    }
    let mut seen: Vec<(String, Text)> = vec![];
    for item in out {
        if !seen.contains(&item) {
            seen.push(item);
        }
    }
    seen
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "call_result_join_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
