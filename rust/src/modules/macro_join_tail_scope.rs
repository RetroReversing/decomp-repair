//! macro_join_tail_scope.py: a brace macro split at its last internal branch, its tail wrapped in a one-shot scope. Complete.
//! `macro_scope_weight::uses` is the Rust twin of the sibling's `uses`; its `LINE` pattern is rebuilt here.
use super::csource::{blank, strip};
use super::integer_repair_support::{edit, view, IDENT};
use super::macro_scope_weight::uses;
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span, Edit};
use super::{cs, rx};
use crate::pyre::MULTILINE;
use std::collections::BTreeMap;

type Text = Vec<char>;
type Site = (usize, usize, usize, Text, (usize, usize), Text);

const FAMILY: &str = "macro_join_tail_scope";
const LIMIT: usize = 40;
const SITES: usize = 8;
const HEAD: &str = "_join_head";
const TAIL: &str = "_join_tail";

fn line_re() -> crate::pyre::Regex {
    rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+({IDENT})(\([^)\n]*\))?([ \t]*)((?:[^\n\\]|\\\n|\\(?!\n))*)$"))], MULTILINE)
}

/// `text.replace('\\\n', ' ')`.
fn join_lines(t: &[char]) -> Text {
    let mut out = vec![];
    let mut i = 0;
    while i < t.len() {
        if t[i] == '\\' && t.get(i + 1) == Some(&'\n') {
            out.push(' ');
            i += 2;
        } else {
            out.push(t[i]);
            i += 1;
        }
    }
    out
}

/// `statements(body)`: the top-level statements of a macro body, or `None` when it does not parse.
fn statements(body: &[char]) -> Option<Vec<Text>> {
    let text = join_lines(body);
    let (mut out, mut start, mut depth, mut i) = (vec![], 0usize, 0i64, 0usize);
    while i < text.len() {
        let c = text[i];
        if c == '(' || c == '[' {
            depth += 1;
        } else if c == ')' || c == ']' {
            depth -= 1;
        } else if c == '{' && depth == 0 {
            let end = close(&text, i, '{', '}');
            let Some(end) = end.filter(|&e| e != 0) else { return None };
            if strip(&text[start..i]).is_empty() {
                out.push(strip(&text[i..end]).to_vec());
                start = end;
                i = end;
                continue;
            }
            depth += 1;
        } else if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
        } else if c == ';' && depth == 0 {
            out.push(strip(&text[start..i + 1]).to_vec());
            start = i + 1;
        }
        i += 1;
    }
    if !strip(&text[start..]).is_empty() || depth != 0 {
        return None;
    }
    Some(out.into_iter().filter(|s| !s.is_empty() && s != &[';']).collect())
}

fn definitions(text: &[char]) -> BTreeMap<Text, Text> {
    let mut out = BTreeMap::new();
    for m in finditer(&line_re(), text, 0, text.len()) {
        out.insert(group(text, &m, 1).to_vec(), group(text, &m, 4).to_vec());
    }
    out
}

fn branchy(text: &[char], defined: &BTreeMap<Text, Text>, seen: &[Text]) -> bool {
    if re(r"\?|\bif\b|&&|\|\||\bfor\b|\bwhile\b|\bswitch\b").search(text, 0).is_some() {
        return true;
    }
    let mut words: Vec<Text> = re(IDENT).find_all(text).iter().map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    words.sort();
    words.dedup();
    for word in words {
        if let Some(def) = defined.get(&word) {
            if !seen.contains(&word) {
                let mut next = seen.to_vec();
                next.push(word.clone());
                if branchy(def, defined, &next) {
                    return true;
                }
            }
        }
    }
    false
}

fn ends_with(t: &[char], s: &str) -> bool {
    let s = cs(s);
    t.len() >= s.len() && t[t.len() - s.len()..] == s[..]
}

fn replace_first(t: &[char], old: &[char], new: &[char]) -> Text {
    if old.is_empty() {
        return [new, t].concat();
    }
    match (0..t.len().saturating_sub(old.len() - 1)).find(|&i| t[i..].starts_with(old)) {
        Some(i) => [&t[..i], new, &t[i + old.len()..]].concat(),
        None => t.to_vec(),
    }
}

fn split_macros(source: &[char], header: &[char]) -> Vec<(Text, (usize, usize), Text)> {
    let mut defined = definitions(header);
    defined.extend(definitions(source));
    let mut found = vec![];
    for line in finditer(&line_re(), source, 0, source.len()) {
        let name = group(source, &line, 1).to_vec();
        let Some(params) = (match (line[4], line[5]) { (Some(a), Some(b)) => Some(source[a..b].to_vec()), _ => None }) else { continue };
        if params.is_empty() {
            continue;
        }
        let body = strip(&join_lines(group(source, &line, 4))).to_vec();
        if ends_with(&name, HEAD) || ends_with(&name, TAIL) || body.first() != Some(&'{') || close(&body, 0, '{', '}') != Some(body.len()) {
            continue;
        }
        let Some(parts) = statements(&body[1..body.len() - 1]) else { continue };
        if parts.len() < 2 {
            continue;
        }
        let mut last = None;
        for (i, s) in parts.iter().enumerate() {
            if branchy(s, &defined, &[name.clone()]) {
                last = Some(i);
            }
        }
        let Some(last) = last else { continue };
        if last == parts.len() - 1 {
            continue;
        }
        let join = |slice: &[Text]| slice.iter().map(|p| p.iter().collect::<String>()).collect::<Vec<_>>().join(" ");
        let n: String = name.iter().collect();
        let p: String = params.iter().collect();
        let text = format!("\n#define {n}{HEAD}{p} {{ {} }}\n#define {n}{TAIL}{p} {{ {} }}", join(&parts[..last + 1]), join(&parts[last + 1..]));
        found.push((name, span(&line, 0), cs(&text)));
    }
    found
}

/// `_python_block_end`.
fn block_end(clean: &[char], position: usize, lo: usize, hi: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut i = position as isize - 1;
    while i >= lo as isize {
        let c = clean[i as usize];
        if c == '}' {
            depth += 1;
        } else if c == '{' {
            if depth == 0 {
                let end = close(clean, i as usize, '{', '}');
                return end.filter(|&e| e != 0 && e <= hi).map(|e| e - 1);
            }
            depth -= 1;
        }
        i -= 1;
    }
    None
}

fn if_chains(clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize)> {
    let mut chains = vec![];
    let region = slice(clean, lo, hi);
    let else_end = re(r"\belse\s*$");
    for hit in re(r"\bif\s*\(").find_all(region) {
        let start = lo + hit[0].unwrap();
        if else_end.search(slice(clean, lo, start), 0).is_some() {
            continue;
        }
        let mut position = start;
        loop {
            let at = if position == start { lo + hit[1].unwrap() - 1 } else { position };
            let Some(paren) = close_paren(clean, at).filter(|&p| p != 0) else { break };
            let Some(block) = re(r"\s*\{").match_at(slice(clean, paren, hi), 0) else { break };
            let Some(end) = close(clean, paren + block[1].unwrap() - 1, '{', '}').filter(|&e| e != 0) else { break };
            let Some(follow) = re(r"\s*else\s*").match_at(slice(clean, end, hi), 0) else {
                chains.push((start, end));
                break;
            };
            let after = end + follow[1].unwrap();
            if clean.get(after) == Some(&'{') {
                if let Some(last) = close(clean, after, '{', '}').filter(|&e| e != 0) {
                    chains.push((start, last));
                }
                break;
            }
            let Some(nested) = re(r"if\s*\(").match_at(slice(clean, after, hi), 0) else { break };
            position = after + nested[1].unwrap() - 1;
        }
    }
    chains
}

/// `variants(source, name, header='')`: `[(family, new_source), ...]`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = blank(source);
    let (lo, hi) = (part.opening + 1, part.end);
    let split = split_macros(source, header);
    if split.is_empty() {
        return vec![];
    }
    let chains = if_chains(&clean, lo, hi);
    let mut sites: Vec<Site> = vec![];
    for (macro_, definition, text) in &split {
        for (a, b) in uses(&clean, macro_, *definition).unwrap_or_default() {
            if lo < a && a < hi {
                if let Some(end) = block_end(&clean, a, lo, hi) {
                    if end >= b {
                        sites.push((a, b, end, macro_.clone(), *definition, text.clone()));
                    }
                }
            }
        }
    }
    sites.sort();
    sites.truncate(SITES);
    if sites.is_empty() {
        return vec![];
    }
    let tail = |site: &Site| -> Edit {
        let (a, b, end, macro_, _, _) = site;
        let use_ = slice(source, *a, *b);
        let head = replace_first(use_, macro_, &[&macro_[..], &cs(HEAD)].concat());
        let rest = rstrip(slice(source, *b, *end));
        let mut text = head;
        text.extend(cs(" do { "));
        text.extend(replace_first(use_, macro_, &[&macro_[..], &cs(TAIL)].concat()));
        text.extend_from_slice(rest);
        text.extend(cs(" } while (0);\n"));
        (*a, *end, text)
    };
    let enclosing = |site: &Site| -> Vec<Edit> {
        let inside: Vec<&(usize, usize)> = chains.iter().filter(|(s, e)| *s < site.0 && site.2 < *e).collect();
        match inside.iter().max() {
            None => vec![],
            Some(&&(s, e)) => vec![(s, s, cs("do { ")), (e, e, cs(" } while (0);"))],
        }
    };
    let child = |chosen: &[&Site], wrap: bool| -> Option<Text> {
        let mut edits: Vec<Edit> = chosen.iter().map(|s| tail(s)).collect();
        if wrap {
            edits.extend(enclosing(chosen[0]));
            if edits.len() == 1 {
                return None;
            }
        }
        let mut spans: Vec<(usize, usize)> = edits.iter().map(|(s, e, _)| (*s, *e)).collect();
        spans.sort();
        if (0..spans.len().saturating_sub(1)).any(|i| spans[i].1 > spans[i + 1].0) {
            return None;
        }
        let mut seen: Vec<(Text, (usize, usize), Text)> = vec![];
        for site in chosen {
            let key = (site.3.clone(), site.4, site.5.clone());
            if !seen.contains(&key) {
                seen.push(key);
            }
        }
        for (_, definition, text) in seen {
            edits.push((definition.1, definition.1, text));
        }
        Some(edit(source, &edits))
    };
    let mut out: Vec<(String, Text)> = vec![];
    for site in &sites {
        for wrap in [false, true] {
            if let Some(made) = child(&[site], wrap) {
                out.push((FAMILY.to_string(), made));
            }
        }
    }
    for i in 0..sites.len() {
        for j in i + 1..sites.len() {
            if let Some(made) = child(&[&sites[i], &sites[j]], false) {
                out.push((FAMILY.to_string(), made));
            }
        }
    }
    let mut unique: Vec<(String, Text)> = vec![];
    for item in out {
        if !unique.contains(&item) {
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "macro_join_tail_scope.variants" => {
            let r = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
