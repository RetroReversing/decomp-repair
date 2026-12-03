//! Rust twin of `mid_label_run_copy.py`: a label in the middle of a block whose run ends in a `goto`, copied in place of
//! an earlier `goto` to it (`mid_label_run_copy`), and its void-function tail form (`tail_label_run_copy`).
//! `variants` answers `None` (`ni`) where Python raises (unbalanced braces seen by `_tail_end`).
use super::csource::strip;
use super::escape;
use super::flag_exit_repairs;
use super::integer_repair_support::{view, View, IDENT};
use super::local_web_split;
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span};
use crate::scan::{py_isalnum, py_isspace};

type Text = Vec<char>;

const FAMILY: &str = "mid_label_run_copy";
const TAIL_FAMILY: &str = "tail_label_run_copy";
const LIMIT: usize = 6;
const RUN_LIMIT: usize = 4000;
const BREAK_RETURN: &str = "loop_break_return";

fn t(x: &str) -> Text {
    x.chars().collect()
}

fn s(x: &[char]) -> String {
    x.iter().collect()
}

fn esc(x: &[char]) -> String {
    s(&escape(x))
}

fn label_re() -> crate::pyre::Regex {
    re(&format!(r"(?<=[;}}])(\s*)({IDENT})\s*:(?!:)"))
}

fn is_word(c: char) -> bool {
    py_isalnum(c) || c == '_'
}

/// `_run(clean, start, end)`.
fn run_end(clean: &[char], start: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    let goto = re(&format!(r"goto\s+{IDENT}\s*;"));
    let mut i = start;
    while i < end {
        let ch = clean[i];
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth < 0 {
                return None;
            }
        } else if depth == 0 && clean[i..].starts_with(&['g', 'o', 't', 'o']) && !is_word(clean[i - 1]) {
            if let Some(h) = goto.match_at(clean, i) {
                return Some(h[1].unwrap());
            }
        }
        i += 1;
    }
    None
}

/// `re.sub(pattern, r'\1', edited, count=1)` for the label pattern: drop the first label's name and colon.
fn drop_label(edited: &[char], label: &[char]) -> Text {
    let r = re(&format!(r"(?<=[;}}])(\s*){}\s*:(?!:)", esc(label)));
    match r.search(edited, 0) {
        Some(m) => {
            let (a, b) = span(&m, 0);
            let mut out = edited[..a].to_vec();
            out.extend_from_slice(group(edited, &m, 1));
            out.extend_from_slice(&edited[b..]);
            out
        }
        None => edited.to_vec(),
    }
}

fn copies(source: &[char], part: &View) -> Vec<Text> {
    let clean = &part.clean;
    let mut out: Vec<Text> = vec![];
    let run_bad = re(&format!(r"\b(?:return|break|continue|case|default)\b|(?<![:\w]){IDENT}\s*:(?!:)"));
    for hit in finditer(&label_re(), clean, part.opening + 1, part.end) {
        let name = group(clean, &hit, 2);
        if name == t("default").as_slice() || name == t("case").as_slice() {
            continue;
        }
        let start = hit[1].unwrap();
        let Some(stop) = run_end(clean, start, part.end) else { continue };
        if stop - start > RUN_LIMIT {
            continue;
        }
        if run_bad.search(&clean[start..stop], 0).is_some() {
            continue;
        }
        let site_pattern = re(&format!(r"(?<=[;{{}}])(\s*)goto\s+{}\s*;", esc(name)));
        let sites: Vec<_> = finditer(&site_pattern, clean, part.opening, part.end).into_iter().filter(|m| !(start <= m[0].unwrap() && m[0].unwrap() < stop)).collect();
        if sites.is_empty() {
            continue;
        }
        let text = strip(&source[start..stop]).to_vec();
        let still = re(&format!(r"goto\s+{}\s*;", esc(name)));
        for site in &sites {
            let lo = site[0].unwrap() + group(clean, site, 1).len();
            let mut edited = source[..lo].to_vec();
            edited.extend_from_slice(&text);
            edited.extend_from_slice(&source[site[1].unwrap()..]);
            if still.search(&edited, 0).is_none() {
                edited = drop_label(&edited, name);
            }
            out.push(edited);
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

/// `_plain_block(clean, opening)`.
fn plain_block(clean: &[char], opening: usize) -> bool {
    let head = rstrip(&clean[..opening]);
    if let Some(&l) = head.last() {
        if "{};:".contains(l) {
            return true;
        }
    }
    if re(r"\belse$").search(head, 0).is_some() {
        return true;
    }
    if head.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i64;
    for i in (0..head.len()).rev() {
        depth += (head[i] == ')') as i64 - (head[i] == '(') as i64;
        if depth == 0 {
            return re(r"\bif\s*$").search(&head[..i], 0).is_some();
        }
    }
    false
}

/// `_skip_else(clean, i, end)`: `Err` is Python raising, `Ok(None)` its `None`.
fn skip_else(clean: &[char], mut i: usize, end: usize) -> Result<Option<usize>, ()> {
    let else_re = re(r"\s*else\b\s*");
    loop {
        let Some(hit) = else_re.match_at(clean, i) else { return Ok(Some(i)) };
        i = hit[1].unwrap();
        if let Some(cond) = re(r"if\s*").match_at(clean, i) {
            let Some(stop) = close_paren(clean, cond[1].unwrap()).filter(|&x| x != 0) else { return Ok(None) };
            i = re(r"\s*").match_at(clean, stop).unwrap()[1].unwrap();
        }
        if i >= end || clean.get(i) != Some(&'{') {
            return Ok(None);
        }
        match close(clean, i, '{', '}').filter(|&x| x != 0) {
            Some(x) => i = x,
            None => return Ok(None),
        }
    }
}

/// `_tail_end(clean, part, start)`.
fn tail_end(clean: &[char], part: &View, start: usize) -> Result<Option<usize>, ()> {
    let mut opened: Vec<usize> = vec![];
    for i in part.opening..start {
        if clean[i] == '{' {
            opened.push(i);
        } else if clean[i] == '}' {
            opened.pop().ok_or(())?;
        }
    }
    if opened.is_empty() {
        return Ok(None);
    }
    let stop = close(clean, *opened.last().unwrap(), '{', '}').ok_or(())? as isize - 1;
    while opened.len() > 1 {
        if !plain_block(clean, *opened.last().unwrap()) {
            return Ok(None);
        }
        let o = opened.pop().unwrap();
        let i = close(clean, o, '{', '}').ok_or(())?;
        let Some(i) = skip_else(clean, i, part.end)? else { return Ok(None) };
        let i = re(r"[\s;]*").match_at(clean, i).unwrap()[1].unwrap();
        if i >= clean.len() || clean[i] != '}' {
            return Ok(None);
        }
    }
    Ok(Some(stop as usize))
}

fn tail_copies(source: &[char], name: &[char]) -> Result<Vec<Text>, ()> {
    let Some(part) = view(source, name) else { return Ok(vec![]) };
    if re(&format!(r"\bvoid\s+{}\s*\(", esc(name))).search(&part.clean[..part.opening], 0).is_none() {
        return Ok(vec![]);
    }
    let clean = &part.clean;
    let mut out: Vec<Text> = vec![];
    let run_bad = re(&format!(r"\b(?:return|break|continue|goto|case|default)\b|(?<![:\w]){IDENT}\s*:(?!:)"));
    for hit in finditer(&label_re(), clean, part.opening + 1, part.end) {
        let label = group(clean, &hit, 2);
        if label == t("default").as_slice() || label == t("case").as_slice() {
            continue;
        }
        let start = hit[1].unwrap();
        let Some(stop) = tail_end(clean, &part, start)? else { continue };
        if !(start < stop && stop - start <= RUN_LIMIT) {
            continue;
        }
        let run = &clean[start..stop];
        if strip(run).is_empty() || run_bad.search(run, 0).is_some() {
            continue;
        }
        let gotos = re(&format!(r"\bgoto\s+{}\s*;", esc(label)));
        let sites: Vec<_> = finditer(&gotos, clean, part.opening, part.end).into_iter().filter(|m| !(start <= m[0].unwrap() && m[0].unwrap() < stop)).collect();
        if sites.is_empty() {
            continue;
        }
        let mut text = t("{ ");
        text.extend_from_slice(strip(&source[start..stop]));
        text.extend(t(" return; }"));
        let mut edited = source.to_vec();
        for site in sites.iter().rev() {
            let mut e = edited[..site[0].unwrap()].to_vec();
            e.extend_from_slice(&text);
            e.extend_from_slice(&edited[site[1].unwrap()..]);
            edited = e;
        }
        edited = drop_label(&edited, label);
        out.push(edited);
        if sites.len() > 1 {
            for site in &sites {
                let mut e = source[..site[0].unwrap()].to_vec();
                e.extend_from_slice(&text);
                e.extend_from_slice(&source[site[1].unwrap()..]);
                out.push(e);
            }
        }
    }
    Ok(out)
}

fn tail_variants(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let copies = tail_copies(source, name)?;
    if copies.is_empty() {
        return Ok(vec![]);
    }
    let mut out: Vec<Text> = vec![copies[0].clone()];
    out.extend(local_web_split::variants(&copies[0], name).into_iter().map(|(_, c)| c));
    out.extend(copies[1..].iter().cloned());
    out.truncate(LIMIT);
    Ok(out.into_iter().map(|x| (TAIL_FAMILY.to_string(), x)).collect())
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let mut out: Vec<(String, Text)> = vec![];
    for copy in copies(source, &part) {
        out.push((FAMILY.to_string(), copy.clone()));
        for (family, child) in flag_exit_repairs::variants(&copy, name) {
            if family == BREAK_RETURN {
                out.push((FAMILY.to_string(), child));
            }
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out.truncate(LIMIT);
    out.extend(tail_variants(source, name).ok()?);
    let _ = slice;
    Some(out)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s as fs, text, tuple};
    match name {
        "mid_label_run_copy.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, x)| tuple(&[fs(&t(f)), fs(x)])))
        }
        _ => None,
    }
}
