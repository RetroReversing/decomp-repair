//! global_copy_forward.py: a local copy of a value stored to a global, read back from the global in the loop that uses it.
use super::csource::{blank, find};
use super::wave3_m_util::*;
use super::{cs, rx};
use crate::pyre::Regex;
use std::collections::BTreeSet;

const FAMILY: &str = "global_copy_forward";
const ID: &str = r"[A-Za-z_]\w*";

fn re_of(s: String) -> Regex { rx(&[&cs(&s)], 0) }
fn contains(t: &[char], re: &Regex) -> bool { re.search(t, 0).is_some() }

/// `_writes(line, name)`.
fn writes(line: &[char], name: &str) -> bool {
    contains(line, &re_of(format!(r"(?<![\w.>])\s*{name}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)")))
        || contains(line, &re_of(format!(r"(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)")))
}

fn split_lines(t: &[char]) -> Vec<Vec<char>> { t.split(|&c| c == '\n').map(|l| l.to_vec()).collect() }
fn s_of(t: &[char]) -> String { t.iter().collect() }

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Vec<char>, Vec<char>)>> {
    let Some(sp) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(opening) = find_ch(&clean, '{', sp.0, sp.1) else { return Some(vec![]) };
    let mut depth = 0i64;
    let mut end = None;
    for i in opening..sp.1.min(clean.len()) {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth == 0 { end = Some(i + 1); break; }
    }
    let Some(end) = end else { return Some(vec![]) };
    let call = re_of(format!(r"(?<![\w.>])(?!sizeof\b|if\b|while\b|for\b|switch\b|return\b){ID}\s*\("));
    let ext = rx(&[&cs(&format!(r"(?m)^[ \t]*extern\s+(?P<type>[\w ]+?)\s+(?P<g>{ID})\s*;"))], 0);
    let types: BTreeSet<Vec<char>> = ext.find_all(&clean[..opening]).iter().map(|m| grp(&clean, m, 2).unwrap().to_vec()).collect();
    if types.is_empty() { return Some(vec![]); }
    let head = &source[..opening + 1];
    let body = &source[opening + 1..end - 1];
    let tail = &source[end - 1..];
    let lines = split_lines(body);
    let comment = rx(&[&cs(r"//.*|/\*.*?\*/")], 0);
    let text: Vec<Vec<char>> = split_lines(&clean[opening + 1..end - 1]).iter().map(|l| sub(&comment, &[], l, 0)).collect();
    let mut options: Vec<(Vec<char>, Vec<char>, usize, Vec<usize>)> = vec![];
    for (s, line) in text.iter().enumerate() {
        let Some(store) = fullmatch(&[&cs(&format!(r"\s*({ID})\s*=\s*({ID})\s*;\s*"))], 0, line) else { continue };
        let (glob, temp) = (grp(line, &store, 1).unwrap().to_vec(), grp(line, &store, 2).unwrap().to_vec());
        if !types.contains(&glob) || types.contains(&temp) { continue; }
        let (g, t) = (s_of(&glob), s_of(&temp));
        let after: Vec<char> = text[s + 1..].join(&'\n');
        if contains(&after, &call) || contains(body, &re_of(format!(r"(?&)\s*{g}\b")))
            || text.iter().enumerate().any(|(i, o)| i != s && writes(o, &g)) { continue; }
        for c in s + 1..text.len() {
            let Some(copy) = fullmatch(&[&cs(&format!(r"\s*({ID})\s*=\s*{t}\s*;\s*"))], 0, &text[c]) else { continue };
            let local = grp(&text[c], &copy, 1).unwrap().to_vec();
            if types.contains(&local) || local == temp { continue; }
            let l = s_of(&local);
            if (s + 1..c).any(|i| writes(&text[i], &t)) { continue; }
            if text.iter().filter(|o| writes(o, &l)).count() != 1 || contains(body, &re_of(format!(r"(?&)\s*{l}\b"))) { continue; }
            let usep = re_of(format!(r"(?<![\w.>]){l}\b"));
            let used: Vec<usize> = (0..text.len()).filter(|&i| contains(&text[i], &usep)).collect();
            let declp = format!(r"\s*[\w ]+\s+\*?{l}\s*;\s*");
            let decls: Vec<usize> = used.iter().copied().filter(|&i| fullmatch(&[&cs(&declp)], 0, &text[i]).is_some()).collect();
            if used.iter().any(|&i| i < c && !decls.contains(&i)) || !used.iter().any(|&i| i > c) { continue; }
            options.push((glob.clone(), local, c, decls));
        }
    }
    if options.is_empty() { return Some(vec![]); }
    let rewrite = |chosen: &[&(Vec<char>, Vec<char>, usize, Vec<usize>)]| -> Vec<char> {
        let mut out: Vec<Option<Vec<char>>> = lines.iter().cloned().map(Some).collect();
        for (glob, local, c, decls) in chosen.iter().map(|x| &**x) {
            let p = re_of(format!(r"(?<![\w.>]){}\b", s_of(local)));
            for i in c + 1..out.len() {
                if let Some(l) = &out[i] { out[i] = Some(sub(&p, glob, l, 0)); }
            }
            out[*c] = None;
            for &i in decls { out[i] = None; }
        }
        let kept: Vec<Vec<char>> = out.into_iter().flatten().collect();
        join(&[head, &kept.join(&'\n'), tail])
    };
    let mut result: Vec<(Vec<char>, Vec<char>)> = options.iter().map(|o| (cs(FAMILY), rewrite(&[o]))).collect();
    if options.len() > 1 {
        let all: Vec<_> = options.iter().collect();
        result.push((cs(FAMILY), rewrite(&all)));
    }
    result.truncate(6);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "global_copy_forward.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |r| list(&r, |(f, t)| tuple(&[s(f), s(t)]))))
        }
        _ => None,
    }
}
