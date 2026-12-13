//! case_temporary_nested_split.py: a switch's shared temporary split per case when the cases nest their first assignment
//! or the switch has labels. Complete for every argument. Uses `case_temporary_repairs::{mentions, rename, fresh}`.
use super::case_temporary_repairs::{depth_at, fresh, mentions, rename, switches};
use super::csource::{blank, find, strip};
use super::pattern_repairs::{close, finditer, group, re, re_m, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "case_temporary_nested_split";
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `pattern.search(text, pos, endpos)`.
fn search_range(r: &Regex, t: &[char], a: usize, b: usize) -> Option<Vec<Option<usize>>> {
    if a > b || a > t.len() {
        return None;
    }
    r.search_from(&t[..b.min(t.len())], a, false)
}

struct Case {
    label: Text,
    start: usize,
    end: usize,
}

/// `_cases(clean, body, nested)`: the switch's own top-level case groups, labels inside them allowed.
fn cases(clean: &[char], body: (usize, usize), nested: &[(usize, usize)]) -> Option<Vec<Case>> {
    let (start, finish) = body;
    let label = re_m(r"^[ \t]*(?:case\b[^:;{}\n]*|default)[ \t]*:(?!:)");
    let mut labels = vec![];
    for m in finditer(&label, clean, start + 1, finish) {
        let s = m[0].unwrap();
        if nested.iter().any(|&(a, b)| a < s && s < b) {
            continue;
        }
        if depth_at(clean, start + 1, s) != 0 {
            return None;
        }
        labels.push(m);
    }
    let mut out = vec![];
    for (k, m) in labels.iter().enumerate() {
        let stop = if k + 1 < labels.len() { labels[k + 1][0].unwrap() } else { finish };
        let mut text = strip(slice(clean, m[0].unwrap(), m[1].unwrap())).to_vec();
        while text.last() == Some(&':') {
            text.pop();
        }
        out.push(Case { label: strip(&text).to_vec(), start: m[1].unwrap(), end: stop });
    }
    Some(out)
}

/// `_enclosing_block(clean, group_start, pos)`: the innermost `{` open at `pos`.
fn enclosing_block(clean: &[char], group_start: usize, pos: usize) -> Option<usize> {
    let mut stack = vec![];
    for k in group_start..pos.min(clean.len()) {
        if clean[k] == '{' {
            stack.push(k);
        } else if clean[k] == '}' {
            stack.pop();
        }
    }
    stack.last().copied()
}

/// `_dominated(clean, name, start, stop)`: `None` no mention, `Some(false)` not dominated, `Some(true)` it is.
fn dominated(clean: &[char], name: &[char], start: usize, stop: usize) -> Option<bool> {
    let pattern = mentions(name);
    let found = finditer(&pattern, clean, start, stop);
    let first = found.first()?;
    let (fs, fe) = (first[0].unwrap(), first[1].unwrap());
    if re(r"\s*=(?!=)").match_at(slice(clean, fe, stop), 0).is_none() {
        return Some(false);
    }
    if re(&format!(r"(?&)\s*{}\b", esc(name))).search(slice(clean, start, stop), 0).is_some() {
        return Some(false);
    }
    let block = enclosing_block(clean, start, fs);
    let last_end = found.last().unwrap()[1].unwrap();
    if let Some(block) = block {
        match close(clean, block, '{', '}') {
            Some(finish) if finish != 0 && last_end <= finish => {}
            _ => return Some(false),
        }
    }
    let other = re_m(r"(?<![\w?:])(?!(?:case|default)\b)([A-Za-z_]\w*)[ \t]*:(?!:)[ \t]*(?:\n|;|\w|\})");
    if finditer(&other, clean, start, stop).iter().any(|m| m[0].unwrap() > fs && m[0].unwrap() < last_end) {
        return Some(false);
    }
    Some(true)
}

struct Decl {
    name: Text,
    start: usize,
    end: usize,
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = match close(&clean, opening, '{', '}') {
        Some(e) if e != 0 => e,
        _ => return vec![],
    };
    let decl_re = re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    let mut declarations: Vec<Decl> = vec![];
    for m in finditer(&decl_re, &clean, opening + 1, end) {
        if depth_at(&clean, opening + 1, m[0].unwrap()) == 0 && !group(&clean, &m, 2).contains(&'(') {
            let n = group(&clean, &m, 3).to_vec();
            if !declarations.iter().any(|d| d.name == n) {
                declarations.push(Decl { name: n, start: m[0].unwrap(), end: m[1].unwrap() });
            }
        }
    }
    let taken: BTreeSet<Text> = re(r"[A-Za-z_]\w*").find_all(source).iter().map(|m| source[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let sw = switches(&clean, opening, end);
    let mut result: Vec<(String, Text)> = vec![];
    let emit = |text: Text, result: &mut Vec<(String, Text)>| {
        if text[..] != *source && !result.iter().any(|(_, t)| *t == text) && result.len() < LIMIT {
            result.push((FAMILY.to_string(), text));
        }
    };
    for body in &sw {
        let nested: Vec<(usize, usize)> = sw.iter().copied().filter(|s| body.0 < s.0 && s.1 < body.1).collect();
        let Some(groups) = cases(&clean, *body, &nested) else { continue };
        if groups.len() < 2 {
            continue;
        }
        for decl in &declarations {
            let var = &decl.name;
            if decl.start > body.0 || re(&format!(r"(?&)\s*{}\b", esc(var))).search(slice(&clean, opening, end), 0).is_some() {
                continue;
            }
            let pattern = mentions(var);
            let outside = [(opening, decl.start), (decl.end, body.0), (body.1, end)];
            if outside.iter().any(|&(a, b)| search_range(&pattern, &clean, a, b).is_some()) {
                continue;
            }
            let mut used: Vec<usize> = vec![];
            let mut bad = false;
            for (k, g) in groups.iter().enumerate() {
                match dominated(&clean, var, g.start, g.end) {
                    None => continue,
                    Some(false) => {
                        bad = true;
                        break;
                    }
                    Some(true) => used.push(k),
                }
            }
            if bad || used.len() < 2 {
                continue;
            }
            let names: Vec<Text> = used.iter().map(|&k| fresh(var, &groups[k].label, k, &taken)).collect();
            let distinct: BTreeSet<&Text> = names.iter().collect();
            if distinct.len() != names.len() {
                continue;
            }
            let name_of = |k: usize| -> &Text { &names[used.iter().position(|&u| u == k).unwrap()] };
            let line = &source[decl.start..decl.end];
            let cut = (0..line.len()).rev().find(|&i| line[i..].starts_with(&var[..])).unwrap();
            let mut plans: Vec<Vec<usize>> = vec![used[1..].to_vec()];
            plans.extend(used.iter().map(|&k| vec![k]));
            if used.len() == 2 {
                plans = vec![vec![used[1]], vec![used[0]]];
            }
            for chosen in plans {
                let mut text = source.to_vec();
                let mut ordered = chosen.clone();
                ordered.sort_by(|a, b| b.cmp(a));
                for &k in &ordered {
                    text = rename(&text, &blank(&text), &[(groups[k].start, groups[k].end)], var, name_of(k));
                }
                let mut lines: Text = vec![];
                for &k in chosen.iter().rev() {
                    lines.extend_from_slice(&line[..cut]);
                    lines.extend_from_slice(name_of(k));
                    lines.extend_from_slice(&line[cut + var.len()..]);
                }
                let mut out = text[..decl.end.min(text.len())].to_vec();
                out.extend(lines);
                out.extend_from_slice(&text[decl.end.min(text.len())..]);
                emit(out, &mut result);
            }
        }
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "case_temporary_nested_split.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
