//! volatile_pointer_reread.py: a volatile global pointer read through the global again, where the target reads it once
//! into the local it stores through. Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::pattern_repairs::{close, finditer, group, re, slice, slice_from, splice, Edit};
use super::{cs, escape};
use std::collections::BTreeSet;

type Text = Vec<char>;

const FAMILY: &str = "volatile_pointer_reread";
const LIMIT: usize = 24;

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// `_volatile_globals(source, header)`.
fn volatile_globals(source: &[char], header: &[char]) -> BTreeSet<Text> {
    let pattern = re(r"\bextern\s+[\w\s]*?\*\s*volatile\s+([A-Za-z_]\w*)\s*(?:\[[^\]]*\])?\s*;");
    let mut out = BTreeSet::new();
    for text in [source, header] {
        let clean = blank(text);
        for m in pattern.find_all(&clean) {
            out.insert(group(&clean, &m, 1).to_vec());
        }
    }
    out
}

/// `_statement_start(clean, pos, opening)`.
fn statement_start(clean: &[char], pos: usize, opening: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut k = pos as isize - 1;
    let tail = re(r"(\w+)\s*$");
    while k > opening as isize {
        let ch = clean[k as usize];
        if ch == ')' {
            depth += 1;
        } else if ch == '(' {
            if depth == 0 {
                let region = slice(clean, opening, k as usize);
                if let Some(m) = tail.search(region, 0) {
                    let w = group(region, &m, 1);
                    if w == cs("for").as_slice() || w == cs("while").as_slice() {
                        return None;
                    }
                }
            } else {
                depth -= 1;
            }
        } else if depth == 0 && (ch == ';' || ch == '{' || ch == '}') {
            return Some(k as usize + 1);
        }
        k -= 1;
    }
    None
}

/// `_statement_end(clean, pos, end)`.
fn statement_end(clean: &[char], pos: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut k = pos;
    while k < end {
        let ch = clean[k];
        if ch == '(' || ch == '{' || ch == '[' {
            depth += 1;
        } else if ch == ')' || ch == '}' || ch == ']' {
            depth -= 1;
            if depth < 0 {
                return None;
            }
        } else if ch == ';' && depth == 0 {
            return Some(k);
        }
        k += 1;
    }
    None
}

/// `_fold_source(...)`: whether an earlier `local = G;` dominates `pos`.
fn fold_source(clean: &[char], local: &[char], glob: &[char], ctype: &[char], pos: usize, opening: usize) -> bool {
    let pattern = re(&format!(
        r"(?<![\w.>]){}\s*=\s*(?:\(\s*{}\s*\*\s*\)\s*)?\(?\s*{}\s*\)?\s*;",
        esc(local),
        esc(ctype),
        esc(glob)
    ));
    let Some(found) = finditer(&pattern, clean, opening, pos).into_iter().last() else { return false };
    let between = slice(clean, found[1].unwrap(), pos);
    let mut depth = 0i64;
    for &ch in between {
        if ch == '{' {
            depth += 1;
        } else if ch == '}' {
            depth -= 1;
            if depth < 0 {
                return false;
            }
        }
    }
    let l = esc(local);
    if re(&format!(r"(?<![\w.>]){l}\s*(?:=(?!=)|\+\+|--|[-+*/&|^]=)")).search(between, 0).is_some() {
        return false;
    }
    if re(&format!(r"(?&)\s*{l}\b")).search(slice(clean, opening, pos), 0).is_some() {
        return false;
    }
    true
}

struct Site {
    assign: bool,
    ms: usize,
    me: usize,
    local: Text,
    glob: Text,
    start: Option<usize>,
}

/// `variants(source, name, header='')`.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(String, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = slice(&clean, span.0, span.1).iter().position(|&c| c == '{').map(|p| p + span.0) else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}') else { return vec![] };
    if end == 0 {
        return vec![];
    }
    let mut sites: Vec<Site> = vec![];
    for glob in volatile_globals(source, header) {
        let read = re(&format!(r"\(\(\s*([A-Za-z_]\w*)\s*\*\s*\)\s*\(?\s*{}\s*\)?\s*\)\s*->", esc(&glob)));
        for m in finditer(&read, &clean, opening, end) {
            let (ms, me) = (m[0].unwrap(), m[1].unwrap());
            let ctype = group(&clean, &m, 1).to_vec();
            let region = slice(&clean, opening, end);
            let c = esc(&ctype);
            let mut locals_: Vec<Text> = vec![];
            for lm in re(&format!(r"(?m)^\s*(?:struct\s+)?{c}\s*\*\s*([A-Za-z_]\w*)\s*(?:=[^;]*)?;")).find_all(region) {
                locals_.push(group(region, &lm, 1).to_vec());
            }
            for lm in re(&format!(r"[{{;]\s*{c}\s*\*\s*([A-Za-z_]\w*)\s*=")).find_all(region) {
                locals_.push(group(region, &lm, 1).to_vec());
            }
            let mut uniq: Vec<Text> = vec![];
            for l in locals_ {
                if !uniq.contains(&l) {
                    uniq.push(l);
                }
            }
            for local in uniq {
                let l = esc(&local);
                let near = slice(&clean, ms, me + 80);
                let first = near.split(|&c| c == ';').next().unwrap_or(&[]);
                if re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).search(first, 0).is_some() {
                    continue;
                }
                if fold_source(&clean, &local, &glob, &ctype, ms, opening) {
                    sites.push(Site { assign: false, ms, me, local, glob: glob.clone(), start: None });
                    break;
                }
                let start = statement_start(&clean, ms, opening);
                let stop = statement_end(&clean, ms, end);
                let (Some(start), Some(stop)) = (start, stop) else { continue };
                if re(&format!(r"(?<![\w.]){l}\s*->")).search(slice(&clean, stop, end), 0).is_none() {
                    continue;
                }
                if re(&format!(r"(?<![\w.>]){l}\s*=(?!=)")).search(slice(&clean, start, stop), 0).is_some() {
                    continue;
                }
                sites.push(Site { assign: true, ms, me, local, glob: glob.clone(), start: Some(start) });
                break;
            }
        }
    }
    if sites.is_empty() {
        return vec![];
    }
    let apply = |chosen: &[&Site]| -> Text {
        let mut ordered: Vec<&Site> = chosen.to_vec();
        ordered.sort_by(|a, b| b.ms.cmp(&a.ms));
        let mut text = source.to_vec();
        for s in ordered {
            let mut repl = s.local.clone();
            repl.extend(cs("->"));
            text = splice(text, &[(s.ms, s.me, repl) as Edit]);
            if s.assign {
                let start = s.start.unwrap();
                let tail = slice_from(source, start);
                let lead_len = tail.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                let lead = &tail[..lead_len];
                let mut r: Text = lead.to_vec();
                r.push(' ');
                r.extend(&s.local);
                r.extend(cs(" = "));
                r.extend(&s.glob);
                r.push(';');
                text = splice(text, &[(start, start + lead_len, r)]);
            }
        }
        text
    };
    let mut result: Vec<(String, Text)> = vec![];
    let mut emit = |text: Text| {
        if text != source && !result.iter().any(|(_, t)| *t == text) && result.len() < LIMIT {
            result.push((FAMILY.into(), text));
        }
    };
    for s in &sites {
        emit(apply(&[s]));
    }
    if sites.len() > 1 {
        let all: Vec<&Site> = sites.iter().collect();
        emit(apply(&all));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "volatile_pointer_reread.variants" => {
            let header = a.get(2).map_or(vec![], |h| text(h));
            Some(list(&variants(&text(a[0]), &text(a[1]), &header), |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
