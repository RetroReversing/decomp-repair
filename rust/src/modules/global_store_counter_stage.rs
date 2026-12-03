//! global_store_counter_stage.py: a value stored to a global before the loops staged in the loops' counter, and the later
//! loops' counters merged into it. Complete for every argument.
use super::cs;
use super::csource::{strip, sub_with};
use super::integer_repair_support::{edit, view, IDENT};
use super::local_weight_ladder::{declaration, parameters};
use super::pattern_repairs::{finditer, group, re, re_m, slice, slice_from, Edit};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "global_store_counter_stage";
const LIMIT: usize = 8;
const WORD: [&str; 8] = ["s32", "u32", "int", "signed int", "unsigned int", "long", "unsigned long", "unsigned"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn loop_re() -> Regex {
    re(r"\b(?:while|for|do)\b")
}
fn mention(name: &[char]) -> Regex {
    re(&format!(r"(?<![\w.>]){}\b", st(name)))
}
/// `pattern.search(text, pos, endpos)`.
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    r.search(t, pos)
}
fn words(t: &[char]) -> String {
    t.split(|&c| crate::scan::py_isspace(c)).filter(|w| !w.is_empty()).map(|w| st(w)).collect::<Vec<_>>().join(" ")
}

/// `_depths(clean, start, end)`.
fn depths(clean: &[char], start: usize, end: usize) -> Vec<i64> {
    let mut depth = 0i64;
    let mut out = vec![];
    for &c in slice(clean, start, end) {
        if c == '}' {
            depth -= 1;
        }
        out.push(depth);
        if c == '{' {
            depth += 1;
        }
    }
    out
}

/// `_block_end(clean, opening)`: the offset where the braces opened at `opening` balance, -1 when they never do.
fn block_end(clean: &[char], opening: usize) -> isize {
    let mut depth = 0i64;
    for at in opening..clean.len() {
        depth += (clean[at] == '{') as i64 - (clean[at] == '}') as i64;
        if depth == 0 {
            return at as isize;
        }
    }
    -1
}

/// `_in_loop(clean, start, at)`.
fn in_loop(clean: &[char], start: usize, at: usize) -> bool {
    for lp in finditer(&loop_re(), clean, start, at) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let limit = (at + 1).min(clean.len());
        let Some(opening) = (le..limit).find(|&i| clean[i] == '{') else { continue };
        if slice(clean, le, opening).contains(&';') && st(&clean[ls..le]) != "for" {
            continue;
        }
        if block_end(clean, opening) > at as isize {
            return true;
        }
    }
    false
}

/// `_loop_blocks(clean, start, end)`.
fn loop_blocks(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut out = vec![];
    for lp in finditer(&loop_re(), clean, start, end) {
        let (ls, le) = (lp[0].unwrap(), lp[1].unwrap());
        let limit = end.min(clean.len());
        let Some(opening) = (le..limit).find(|&i| clean[i] == '{') else { continue };
        if st(&clean[ls..le]) != "for" && slice(clean, le, opening).contains(&';') {
            continue;
        }
        let close = block_end(clean, opening);
        if close > 0 {
            out.push((opening, close as usize));
        }
    }
    out
}

/// `_wrapped(text)`: one parenthesised expression.
fn wrapped(text: &[char]) -> bool {
    if !(text.first() == Some(&'(') && text.last() == Some(&')')) {
        return false;
    }
    let mut depth = 0i64;
    for (at, &c) in text.iter().enumerate() {
        depth += (c == '(') as i64 - (c == ')') as i64;
        if depth == 0 && at < text.len() - 1 {
            return false;
        }
    }
    true
}

/// `_inline_scratch(source, clean, opening, close, counter)`: `None` is the Python `None`.
fn inline_scratch(source: &[char], clean: &[char], opening: usize, close: usize, counter: &[char]) -> Option<Vec<Edit>> {
    let m = mention(counter);
    let c = st(counter);
    let hits: Vec<usize> = finditer(&m, clean, opening, close).iter().map(|h| h[0].unwrap()).collect();
    if hits.is_empty() {
        return Some(vec![]);
    }
    let mut edits: Vec<Edit> = vec![];
    let mut used: Vec<usize> = vec![];
    let region = slice(clean, opening, close);
    let assign = re(&format!(r"(?<![\w.>]){c}\s*=(?!=)\s*([^;{{}}]+);"));
    let bad = re(&format!(r"{IDENT}\s*\(|\+\+|--|(?<![=!<>])=(?!=)"));
    let next_re = re(r"\s*([^;{}]+);");
    let own = re(&format!(r"\s*{c}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)"));
    let blank_tail = re(r"[ \t]*\n");
    let word_only = re(r"\w+\Z");
    for hit in assign.find_all(region) {
        let at = opening + hit[0].unwrap();
        let hit_end = opening + hit[1].unwrap();
        let x = strip(group(region, &hit, 1)).to_vec();
        if m.search(&x, 0).is_some() || bad.search(&x, 0).is_some() {
            return None;
        }
        let nxt = next_re.match_at(slice(clean, hit_end, close), 0)?;
        let s_start = hit_end + nxt[2].unwrap();
        let s_end = hit_end + nxt[3].unwrap();
        let reads: Vec<usize> = finditer(&m, clean, s_start, s_end).iter().map(|r| r[0].unwrap()).collect();
        if reads.len() != 1 || own.match_at(slice(clean, s_start, s_end), 0).is_some() {
            return None;
        }
        let line_start = source[..at.min(source.len())].iter().rposition(|&ch| ch == '\n').map_or(0, |i| i + 1);
        let tail = blank_tail.match_at(slice_from(source, hit_end), 0);
        if strip(slice(source, line_start, at)).is_empty() && tail.is_some() {
            edits.push((line_start, hit_end + tail.unwrap()[1].unwrap(), vec![]));
        } else {
            edits.push((at, hit_end + nxt[2].unwrap(), vec![]));
        }
        let replacement: Text = if wrapped(&x) || word_only.match_at(&x, 0).is_some() {
            x.clone()
        } else {
            let mut t = vec!['('];
            t.extend_from_slice(&x);
            t.push(')');
            t
        };
        edits.push((reads[0], reads[0] + counter.len(), replacement));
        used.push(at);
        used.push(reads[0]);
    }
    if hits.iter().any(|h| !used.contains(h)) {
        return None;
    }
    Some(edits)
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let (start, end) = (part.opening + 1, part.end);
    let depth = depths(clean, start, end);
    let params: BTreeSet<Text> = parameters(&part).into_iter().collect();
    let mut locals: Vec<Text> = vec![];
    let mut top: Vec<(Text, (usize, usize, String))> = vec![];
    let region = slice(clean, start, end);
    let mut pos = 0usize;
    while pos < region.len() {
        let nl = region[pos..].iter().position(|&c| c == '\n').map(|i| pos + i + 1);
        let line_end = nl.unwrap_or(region.len());
        let line = &region[pos..line_end];
        let trimmed = if line.last() == Some(&'\n') { &line[..line.len() - 1] } else { line };
        if let Some(m) = declaration(trimmed) {
            let kind = words(group(trimmed, &m, 2));
            let nm = group(trimmed, &m, 4).to_vec();
            if !locals.contains(&nm) {
                locals.push(nm.clone());
            }
            if depth[pos] == 0 && !group(trimmed, &m, 3).contains(&'*') && m[10].is_none() && WORD.contains(&kind.as_str()) {
                let value = (start + pos, start + line_end, kind);
                match top.iter_mut().find(|t| t.0 == nm) {
                    Some(t) => t.1 = value,
                    None => top.push((nm, value)),
                }
            }
        }
        pos = line_end;
    }
    let mut known: BTreeSet<Text> = locals.into_iter().collect();
    known.extend(params);
    let mut result: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![];
    let mut add = |text: Text, result: &mut Vec<(String, Text)>| {
        if text != source && !seen.contains(&text) {
            seen.push(text.clone());
            result.push((FAMILY.to_string(), text));
        }
    };
    let store_re = re_m(&format!(r"^([ \t]*)({IDENT})\s*=(?!=)\s*([^;{{}}]+);"));
    let constant = re(r"(?:\(?\s*-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*\s*\)?)\Z");
    let call = re(&format!(r"{IDENT}\s*\(|\+\+|--"));
    let ident = re(IDENT);
    for store in store_re.find_all(region) {
        let g = group(region, &store, 2).to_vec();
        let g_start = store[4].unwrap();
        let at = start + g_start;
        if depth[g_start] != 0 || known.contains(&g) {
            continue;
        }
        let expr = strip(group(region, &store, 3)).to_vec();
        let named = ident.find_all(&expr).iter().any(|w| known.contains(group(&expr, w, 0)));
        if constant.match_at(&expr, 0).is_some() || call.search(&expr, 0).is_some() || !named {
            continue;
        }
        let stmt_end = start + store[1].unwrap();
        for (counter, (_d_start, d_end, kind)) in &top {
            let m = mention(counter);
            let c = st(counter);
            if search_in(&m, clean, *d_end, at).is_some() || m.search(&expr, 0).is_some() {
                continue;
            }
            let Some(first) = search_in(&m, clean, stmt_end, end) else { continue };
            let assign_head = re(&format!(r"{c}\s*=(?!=)"));
            if assign_head.match_at(clean, first[0].unwrap()).is_none() {
                continue;
            }
            if !in_loop(clean, stmt_end, first[0].unwrap()) {
                continue;
            }
            let indent = st(group(region, &store, 1));
            let gname = st(&g);
            let e_text = strip(slice(source, start + store[6].unwrap(), start + store[7].unwrap()));
            let staged: Edit = (
                start + store[0].unwrap(),
                start + store[1].unwrap(),
                cs(&format!("{indent}{c} = {};\n{indent}{gname} = {c};", st(e_text))),
            );
            add(edit(source, &[staged.clone()]), &mut result);
            let mut merges: Vec<Edit> = vec![staged];
            for (opening, close) in loop_blocks(clean, stmt_end, end) {
                let inside = slice(clean, opening + 1, close);
                for decl in re_m(r"^[^\n]*\n").find_all(inside) {
                    let (ds, de) = (decl[0].unwrap(), decl[1].unwrap());
                    if depth[opening + 1 + ds - start] != depth[opening - start] + 1 {
                        continue;
                    }
                    let line = &inside[ds..de - 1];
                    let Some(dm) = declaration(line) else { continue };
                    if dm[10].is_some() || group(line, &dm, 3).contains(&'*') || words(group(line, &dm, 2)) != *kind {
                        continue;
                    }
                    let other = group(line, &dm, 4).to_vec();
                    if other == *counter {
                        continue;
                    }
                    let Some(inner) = inline_scratch(source, clean, opening, close, counter) else { continue };
                    if let Some(after) = search_in(&m, clean, close, end) {
                        if assign_head.match_at(clean, after[0].unwrap()).is_none() {
                            continue;
                        }
                    }
                    if search_in(&mention(&other), clean, close, end).is_some() {
                        continue;
                    }
                    let d0 = opening + 1 + ds;
                    merges.push((d0, d0 + (de - ds), vec![]));
                    let rename = mention(&other);
                    for (a, b, text) in inner {
                        merges.push((a, b, sub_with(&rename, &text, |_, _| counter.clone())));
                    }
                    for hit in finditer(&mention(&other), clean, d0 + (de - ds), close) {
                        merges.push((hit[0].unwrap(), hit[1].unwrap(), counter.clone()));
                    }
                }
            }
            if merges.len() > 1 {
                add(edit(source, &merges), &mut result);
            }
            if result.len() >= LIMIT {
                return result;
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_store_counter_stage.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
