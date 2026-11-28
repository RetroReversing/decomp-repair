//! identical_run_goto.py: an identical run of statements written twice, the earlier copy a `goto` into the later one.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::HashSet;

const FAMILY: &str = "identical_run_goto";
const LIMIT: usize = 12;
const MIN_LINES: usize = 2;
const MIN_CHARS: usize = 60;
type S = Vec<char>;

fn declaration() -> Regex {
    rx(&[&cs(r"^(?:register\s+|static\s+|volatile\s+|const\s+)*(?:unsigned\s+|signed\s+)?(?:void|char|short|int|long|float|double|[us](?:8|16|32|64)|f(?:32|64)|[A-Z]\w*)\b[\s*]+\w+\s*(?:\[[^\]]*\])?\s*(?:=[^=].*)?;$")], 0)
}

/// `' '.join(text.split())`.
fn norm(t: &[char]) -> S {
    let mut out: S = vec![];
    let mut i = 0;
    while i < t.len() {
        while i < t.len() && py_isspace(t[i]) { i += 1; }
        let a = i;
        while i < t.len() && !py_isspace(t[i]) { i += 1; }
        if i > a {
            if !out.is_empty() { out.push(' '); }
            out.extend_from_slice(&t[a..i]);
        }
    }
    out
}

fn lines(clean: &[char], source: &[char], opening: usize, end: usize) -> Vec<(usize, usize, S)> {
    let mut result = vec![];
    let mut pos = opening + 1;
    while pos < end {
        let stop = (pos..end.min(source.len())).find(|&i| source[i] == '\n').unwrap_or(end);
        result.push((pos, stop, norm(&clean[pos..stop])));
        pos = stop + 1;
    }
    result
}

fn count(k: &[char], c: char) -> i64 { k.iter().filter(|&&x| x == c).count() as i64 }

fn balanced(keys: &[&S]) -> bool {
    let mut depth = 0;
    for k in keys {
        depth += count(k, '{') - count(k, '}');
        if depth < 0 { return false; }
    }
    depth == 0
}

fn plain(keys: &[&S], decl: &Regex, label: &Regex, barred: &Regex) -> bool {
    keys.iter().all(|k| !(k.is_empty() || decl.match_at(k, 0).is_some() || label.match_at(k, 0).is_some() || barred.search(k, 0).is_some() || k.contains(&'#')))
}

fn is_break(k: &[char]) -> bool { k.iter().copied().eq("break;".chars()) }
fn is_close(k: &[char]) -> bool { k == ['}'] }

fn tail(keys: &[S], at: usize) -> Option<usize> {
    let (mut at, mut n) = (at, 0);
    while at < keys.len() && is_close(&keys[at]) { at += 1; n += 1; }
    if at < keys.len() && is_break(&keys[at]) { Some(n) } else { None }
}

fn runs(keys: &[S]) -> Vec<(usize, usize, usize)> {
    let (decl, label, barred) = (declaration(), rx(&[&cs(r"^\w+\s*:(?!:)")], 0), rx(&[&cs(r"\b(?:case|default|return|goto|switch|for|while|do|asm)\b")], 0));
    let mut found = vec![];
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    for i in 0..keys.len() {
        if keys[i].is_empty() { continue; }
        for j in i + 1..keys.len() {
            if keys[j] != keys[i] || seen.contains(&(i, j)) { continue; }
            let mut n = 0;
            while j + n < keys.len() && i + n < j && keys[i + n] == keys[j + n] && !keys[i + n].is_empty() {
                seen.insert((i + n, j + n));
                n += 1;
            }
            let mut start = 0;
            while start < n && keys[i + start] == ['{'] { start += 1; }
            let mut run: Vec<&S> = keys[i + start..i + n].iter().collect();
            while let Some(l) = run.last() {
                if is_break(l) || is_close(l) { run.pop(); } else { break; }
            }
            let cnt = run.len();
            if cnt < MIN_LINES || !balanced(&run) || !plain(&run, &decl, &label, &barred) { continue; }
            if run.iter().map(|k| k.len()).sum::<usize>() < MIN_CHARS { continue; }
            let (end_i, end_j) = (i + start + cnt, j + start + cnt);
            if tail(keys, end_i).is_none() || tail(keys, end_j).is_none() { continue; }
            found.push((i + start, j + start, cnt));
        }
    }
    found
}

fn statement_start(keys: &[S], at: usize) -> bool {
    let before: &[char] = keys[..at].iter().rev().find(|k| !k.is_empty()).map_or(&[], |k| k.as_slice());
    let ends = |c: &[char]| before.last().map_or(false, |l| c.contains(l));
    let starts = ["if", "else", "while", "for"].iter().any(|p| before.len() >= p.len() && before[..p.len()].iter().copied().eq(p.chars()));
    ends(&['{']) || (ends(&[';', '}', ':']) && !starts)
}

fn indent(t: &[char]) -> S { t.iter().copied().take_while(|c| *c == ' ' || *c == '\t').collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let end = span.1;
    let ls = lines(&clean, source, opening, end);
    let keys: Vec<S> = ls.iter().map(|l| l.2.clone()).collect();
    let mut result: Vec<(S, S)> = vec![];
    let mut rs = runs(&keys);
    rs.sort_by_key(|r| std::cmp::Reverse(r.2));
    for (pair, &(i, j, n)) in rs.iter().enumerate() {
        let pair = pair + 1;
        for (jump, land) in [(i, j), (j, i)] {
            if !statement_start(&keys, land) { continue; }
            let label = format!("shared_run_{pair}");
            let first = ls[land].0;
            let ind = indent(&source[first..ls[land].1]);
            let start = ls[jump].0;
            let mut goto = indent(&source[start..ls[jump].1]);
            goto.extend(cs(&format!("goto {label};")));
            let mut marker = ind;
            marker.extend(cs(&format!("{label}:\n")));
            let cut = ls[jump + n - 1].1;
            let text: S = if jump < land {
                let mut later = source[..first].to_vec();
                later.extend_from_slice(&marker);
                later.extend_from_slice(&source[first..]);
                let mut t = later[..start].to_vec();
                t.extend_from_slice(&goto);
                t.extend_from_slice(&later[cut.min(later.len())..]);
                t
            } else {
                let mut later = source[..start].to_vec();
                later.extend_from_slice(&goto);
                later.extend_from_slice(&source[cut..]);
                let mut t = later[..first].to_vec();
                t.extend_from_slice(&marker);
                t.extend_from_slice(&later[first..]);
                t
            };
            if text != source && !result.iter().any(|r| r.1 == text) {
                result.push((cs(FAMILY), text));
            }
        }
    }
    result.truncate(LIMIT);
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "identical_run_goto.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
