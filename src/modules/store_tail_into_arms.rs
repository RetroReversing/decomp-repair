//! store_tail_into_arms.py: a store m2c made once after an `if`/`else` chain, from variables each arm set, written in every
//! arm with the arms' own variables. Complete for every argument.
use super::case_temporary_repairs::mentions;
use super::cs;
use super::csource::{blank, find, strip, sub_with};
use super::pattern_repairs::{close, finditer, group, re, re_m, rstrip, slice, splice, Edit};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

const FAMILY: &str = "store_tail_into_arms";
const LIMIT: usize = 8;
const ID: &str = r"[A-Za-z_]\w*";
const ASSIGN: &str = r"[ \t]*[^;={}\n()]*(?:\([^;{}]*\))?[^;={}\n]*?=(?!=)[^;{}]+;";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn search_in(r: &Regex, t: &[char], pos: usize, endpos: usize) -> Option<Vec<Option<usize>>> {
    let t = &t[..endpos.min(t.len())];
    r.search(t, pos)
}
fn skip(text: &[char], mut k: usize) -> usize {
    while k < text.len() && py_isspace(text[k]) {
        k += 1;
    }
    k
}
fn at_char(t: &[char], i: usize) -> Option<char> {
    t.get(i).copied()
}
fn ids(t: &[char]) -> BTreeSet<Text> {
    re(ID).find_all(t).iter().map(|m| group(t, m, 0).to_vec()).collect()
}
fn no_space(t: &[char]) -> Text {
    sub_with(&re(r"\s+"), t, |_, _| vec![])
}

type Parsed = (usize, usize, usize, usize);

/// `_parse_if(clean, at)`.
fn parse_if(clean: &[char], at: usize) -> Option<Parsed> {
    let m = re(r"if\s*\(").match_at(clean, at)?;
    let cond_end = close(clean, m[1].unwrap() - 1, '(', ')').filter(|&e| e != 0)?;
    let then_open = skip(clean, cond_end);
    if at_char(clean, then_open) != Some('{') {
        return None;
    }
    let then_close = close(clean, then_open, '{', '}').filter(|&e| e != 0)? - 1;
    let k = skip(clean, then_close + 1);
    re(r"else\b").match_at(clean, k)?;
    let else_open = skip(clean, k + 4);
    if at_char(clean, else_open) != Some('{') {
        return None;
    }
    let else_close = close(clean, else_open, '{', '}').filter(|&e| e != 0)?;
    Some((then_open, then_close, else_open, else_close - 1))
}

fn if_at(clean: &[char], at: usize) -> Option<Parsed> {
    if re(r"if\s*\(").match_at(clean, at).is_some() {
        parse_if(clean, at)
    } else {
        None
    }
}

/// `_statements(clean, lo, hi)`: `None` is the Python `None`.
fn statements(clean: &[char], lo: usize, hi: usize) -> Option<Vec<(usize, usize)>> {
    let mut out = vec![];
    let mut k = lo;
    loop {
        k = skip(clean, k);
        if k >= hi {
            return Some(out);
        }
        let start = k;
        if let Some(p) = if_at(clean, k) {
            k = p.3 + 1;
        } else {
            while k < hi && !(clean[k] == ';' || clean[k] == '{') {
                k += 1;
            }
            if k < hi && clean[k] == '{' {
                k = close(clean, k, '{', '}').filter(|&e| e != 0)?;
            } else {
                k += 1;
            }
        }
        out.push((start, k));
    }
}

type Leaf = (usize, usize, Vec<(usize, usize)>);

/// `_leaves(clean, lo, hi, tail)`.
fn leaves(clean: &[char], lo: usize, hi: usize, tail: &[(usize, usize)]) -> Option<Vec<Leaf>> {
    let stmts = statements(clean, lo, hi)?;
    for (number, &(a, b)) in stmts.iter().enumerate() {
        if let Some(p) = if_at(clean, a) {
            if p.3 + 1 == b {
                let mut now: Vec<(usize, usize)> = stmts[number + 1..].to_vec();
                now.extend_from_slice(tail);
                let mut out = vec![];
                for (o, c) in [(p.0, p.1), (p.2, p.3)] {
                    out.extend(leaves(clean, o + 1, c, &now)?);
                }
                return Some(out);
            }
        }
    }
    Some(vec![(lo, hi, tail.to_vec())])
}

/// `_tail_statement(clean, at, end)`: `(start, end, text)`.
fn tail_statement(clean: &[char], at: usize) -> Option<(usize, usize, Text)> {
    let assign = re(ASSIGN);
    if re(r"if\s*\(").match_at(clean, at).is_some() {
        let (to, tc, eo, ec) = parse_if(clean, at)?;
        let a = strip(slice(clean, to + 1, tc)).to_vec();
        let b = strip(slice(clean, eo + 1, ec)).to_vec();
        let full = re(&format!(r"(?:{ASSIGN})\Z"));
        if !a.is_empty() && no_space(&a) == no_space(&b) && full.match_at(&a, 0).is_some() && a.iter().filter(|&&c| c == ';').count() == 1 {
            return Some((at, ec + 1, a));
        }
        return None;
    }
    if re(r"(?:return|while|for|do|switch|goto|break|continue)\b").match_at(clean, at).is_some() {
        return None;
    }
    let m = assign.match_at(clean, at)?;
    let whole = &clean[at..m[1].unwrap()];
    if whole.iter().filter(|&&c| c == ';').count() == 1 {
        return Some((at, m[1].unwrap(), strip(whole).to_vec()));
    }
    None
}

/// `_declaration(kind, name)`.
fn declaration(kind: &[char], name: &[char]) -> String {
    let k = sub_with(&re(r"\bregister\s+"), kind, |_, _| vec![]);
    let k = strip(&k).to_vec();
    let sep = if k.last() == Some(&'*') { "" } else { " " };
    format!("{}{}{};", st(&k), sep, st(name))
}

/// `_build(...)`.
#[allow(clippy::too_many_arguments)]
fn build(
    source: &[char],
    clean: &[char],
    declared: &BTreeMap<Text, Text>,
    taken: &mut BTreeSet<Text>,
    chain: (usize, Parsed),
    tail: &(usize, usize, Text),
    end: usize,
    pointers: bool,
) -> Option<Text> {
    let (at, (then_open, then_close, else_open, else_close)) = chain;
    let (tail_start, tail_end, tail_text) = tail;
    let mut lvs: Vec<Leaf> = vec![];
    for (o, c) in [(then_open, then_close), (else_open, else_close)] {
        lvs.extend(leaves(clean, o + 1, c, &[])?);
    }
    let mut suffixes: Vec<(usize, usize)> = vec![];
    for (_, _, extra) in &lvs {
        for s in extra {
            if !suffixes.contains(s) {
                suffixes.push(*s);
            }
        }
    }
    let mut texts: Vec<Text> = vec![];
    for (lo, hi, extra) in &lvs {
        let mut t = slice(clean, *lo, *hi).to_vec();
        for (a, b) in extra {
            t.push('\n');
            t.extend_from_slice(slice(clean, *a, *b));
        }
        t.push('\n');
        t.extend_from_slice(tail_text);
        texts.push(t);
    }
    let mut mentioned = ids(tail_text);
    for &(a, b) in &suffixes {
        mentioned.extend(ids(slice(clean, a, b)));
    }
    let mut private: Vec<Text> = vec![];
    for var in mentioned.iter().filter(|v| declared.contains_key(*v)) {
        let ty = &declared[var];
        if st(ty).contains("volatile") || (!pointers && ty.contains(&'*')) {
            continue;
        }
        let pattern = mentions(var);
        if search_in(&pattern, clean, *tail_end, end).is_some()
            || re(&format!(r"(?&)\s*{}\b", st(var))).search(slice(clean, at, *tail_end), 0).is_some()
        {
            continue;
        }
        let mut inside: usize = lvs.iter().map(|(lo, hi, _)| pattern.find_all(slice(clean, *lo, *hi)).len()).sum();
        inside += suffixes.iter().map(|&(a, b)| pattern.find_all(slice(clean, a, b)).len()).sum::<usize>();
        inside += pattern.find_all(slice(clean, *tail_start, *tail_end)).len();
        if pattern.find_all(slice(clean, at, *tail_end)).len() != inside {
            continue;
        }
        let eq = re(r"\s*=(?!=)");
        let before = re(r"(?:^|[;{}])\s*$");
        let mut ok = true;
        for t in &texts {
            let Some(first) = pattern.search(t, 0) else {
                ok = false;
                break;
            };
            if eq.match_at(&t[first[1].unwrap()..], 0).is_none() || before.search(&t[..first[0].unwrap()], 0).is_none() {
                ok = false;
                break;
            }
        }
        if ok {
            private.push(var.clone());
        }
    }
    let plain = re(&format!(r"\s*({ID})\s*=(?!=)")).match_at(tail_text, 0);
    let reads = ids(match &plain {
        Some(m) => &tail_text[m[1].unwrap()..],
        None => tail_text,
    });
    if private.is_empty() || !private.iter().any(|p| reads.contains(p)) {
        return None;
    }
    let mut cuts: Vec<Edit> = vec![(*tail_start, *tail_end, vec![])];
    cuts.extend(suffixes.iter().map(|&(a, b)| (a, b, vec![])));
    for (k, (lo, hi, extra)) in lvs.iter().enumerate() {
        let k = k + 1;
        let mut names: Vec<(Text, Text)> = vec![];
        for var in &private {
            let mut fresh = cs(&format!("{}_{}", st(var), k));
            while taken.contains(&fresh) {
                fresh.push('_');
            }
            taken.insert(fresh.clone());
            names.push((var.clone(), fresh));
        }
        let ls = source[..(*hi).min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let close_indent: Text = source[ls.min(source.len())..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
        let mut indent = close_indent.clone();
        indent.extend(cs("  "));
        let mut body = rstrip(slice(source, *lo, *hi)).to_vec();
        for (a, b) in extra {
            body.push('\n');
            body.extend_from_slice(&indent);
            body.extend_from_slice(strip(slice(source, *a, *b)));
        }
        body.push('\n');
        body.extend_from_slice(&indent);
        body.extend_from_slice(tail_text);
        for (var, fresh) in &names {
            let r = re(&format!(r"(?<![\w.])(?<!->){}\b", st(var)));
            body = sub_with(&r, &body, |_, _| fresh.clone());
        }
        let mut decls: Text = vec![];
        for (v, (_, fresh)) in private.iter().zip(names.iter()) {
            decls.push('\n');
            decls.extend_from_slice(&indent);
            decls.extend(cs(&declaration(&declared[v], fresh)));
        }
        let mut text = decls;
        text.extend(body);
        text.push('\n');
        text.extend_from_slice(&close_indent);
        cuts.push((*lo, *hi, text));
    }
    cuts.sort();
    cuts.reverse();
    let result = splice(source.to_vec(), &cuts);
    let blank_line = re(r"\n[ \t]*\n(\s*\})");
    Some(sub_with(&blank_line, &result, |t, m| {
        let mut r = vec!['\n'];
        r.extend_from_slice(group(t, m, 1));
        r
    }))
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let lim = span.1.min(clean.len());
    let Some(opening) = (span.0..lim).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    let taken = ids(source);
    let mut out: Vec<(String, Text)> = vec![];
    let decl_re = re_m(r"^([ \t]*)((?!(?:return|goto|else|case|default|break|continue)\b)[A-Za-z_][\w \t]*?[ \t*]+)([A-Za-z_]\w*)[ \t]*;[ \t]*\n");
    for hit in re(r"\bif\s*\(").find_all(slice(&clean, opening, end)) {
        let at = opening + hit[0].unwrap();
        // an `else if`, or the unbraced body of another statement: what follows its arms is not its tail alone
        if !matches!(rstrip(&clean[..at]).last(), Some('{' | '}' | ';' | ':')) {
            continue;
        }
        let Some(parsed) = parse_if(&clean, at) else { continue };
        let Some(tail) = tail_statement(&clean, skip(&clean, parsed.3 + 1)) else { continue };
        let mut found: BTreeMap<Text, Option<Text>> = BTreeMap::new();
        for m in finditer(&decl_re, &clean, opening + 1, at) {
            let between = slice(&clean, m[1].unwrap(), at);
            let opens = between.iter().filter(|&&c| c == '{').count();
            let closes = between.iter().filter(|&&c| c == '}').count();
            let nm = group(&clean, &m, 3).to_vec();
            if closes <= opens {
                if found.contains_key(&nm) {
                    found.insert(nm, None);
                } else {
                    found.insert(nm, Some(group(&clean, &m, 2).to_vec()));
                }
            }
        }
        let declared: BTreeMap<Text, Text> = found.into_iter().filter_map(|(k, v)| v.map(|v| (k, v))).collect();
        for pointers in [false, true] {
            let mut t = taken.clone();
            if let Some(child) = build(source, &clean, &declared, &mut t, (at, parsed), &tail, end, pointers) {
                if child != source && out.iter().all(|(_, o)| *o != child) {
                    out.push((FAMILY.to_string(), child));
                }
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "store_tail_into_arms.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
