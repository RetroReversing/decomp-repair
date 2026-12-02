//! else_if_guard_thread.py: consecutive `else if` arms that open with the same test, nested under it so its false case
//! jumps past all of them. Complete except where the Python raises (a `||` or `&&` that only a comment hides from
//! `clean` but not from `source`), which answers `ni`.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{finditer, re, slice};
use super::wave3_m_util::{grp, strip, sub};
use super::{cs, escape};

type Text = Vec<char>;

const FAMILY: &str = "else_if_guard_thread";
const LIMIT: usize = 4;
const LABEL: &str = "chain_done";

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    st(&escape(t))
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n')
}

fn python_close(text: &[char], at: usize, opening: char, closing: char) -> Option<usize> {
    let mut depth = 0i64;
    for position in at..text.len() {
        depth += (text[position] == opening) as i64;
        depth -= (text[position] == closing) as i64;
        if depth == 0 {
            return Some(position);
        }
    }
    None
}

pub fn statement_end(text: &[char], mut at: usize) -> Option<usize> {
    while at < text.len() && is_ws(text[at]) {
        at += 1;
    }
    if at >= text.len() {
        return None;
    }
    if text[at] == '{' {
        return python_close(text, at, '{', '}').map(|e| e + 1);
    }
    if re(r"\bif[ \t\n]*\(").match_at(text, at).is_some() {
        let arm = arm(text, at)?;
        return match re(r"[ \t\n]*else\b[ \t\n]*").match_at(text, arm.2) {
            Some(o) => statement_end(text, o[1].unwrap()),
            None => Some(arm.2),
        };
    }
    let end = (at..text.len()).find(|&k| text[k] == ';')?;
    if text[at..end].contains(&'{') { None } else { Some(end + 1) }
}

type Arm = ((usize, usize), (usize, usize), usize);

fn arm(text: &[char], at: usize) -> Option<Arm> {
    let hit = re(r"\bif[ \t\n]*\(").match_at(text, at)?;
    let paren = hit[1].unwrap() - 1;
    let shut = python_close(text, paren, '(', ')')?;
    let mut body = shut + 1;
    while body < text.len() && is_ws(text[body]) {
        body += 1;
    }
    if body >= text.len() || text[body] != '{' {
        return None;
    }
    let end = python_close(text, body, '{', '}')?;
    Some(((paren + 1, shut), (body + 1, end), end + 1))
}

/// `_terms(condition)`: `None` for a top-level `||`.
fn terms(condition: &[char]) -> Option<Vec<Text>> {
    let (mut out, mut depth, mut start) = (vec![], 0i64, 0usize);
    for position in 0..condition.len() {
        let c = condition[position];
        depth += (c == '(' || c == '[') as i64;
        depth -= (c == ')' || c == ']') as i64;
        if depth == 0 && condition[position..].starts_with(&['&', '&']) {
            out.push(strip(&condition[start.min(position)..position]).to_vec());
            start = position + 2;
        } else if depth == 0 && condition[position..].starts_with(&['|', '|']) {
            return None;
        }
    }
    out.push(strip(if start <= condition.len() { &condition[start..] } else { &[] }).to_vec());
    Some(out)
}

fn aliases(body: &[char]) -> Vec<(Text, Text)> {
    let alias = re(r"(?<![\w.>])([A-Za-z_]\w*)[ \t]*=[ \t]*([A-Za-z_]\w*(?:\[\d+\])?)[ \t]*;");
    let mut found: Vec<(Text, Text)> = vec![];
    for hit in alias.find_all(body) {
        let (local, value) = (grp(body, &hit, 1).unwrap().to_vec(), grp(body, &hit, 2).unwrap().to_vec());
        let base: Text = value.iter().copied().take_while(|&c| c != '[').collect();
        let b = esc(&base);
        let stored = re(&format!(r"(?<![\w.>]){b}\b(?:\[[^\]\n]*\])?[ \t]*(?:[-+*/|&^]?=(?!=)|\+\+|--)"));
        let sets = re(&format!(r"(?<![\w.>]){}\b[ \t]*(?:[-+*/|&^]?=(?!=)|\+\+|--)", esc(&local)));
        if sets.find_all(body).len() == 1 && stored.search(body, 0).is_none() && re(&format!(r"\b{b}\b")).search(body, 0).is_some() {
            if let Some(s) = found.iter_mut().find(|(l, _)| *l == local) {
                s.1 = value;
            } else {
                found.push((local, value));
            }
        }
    }
    found
}

fn canonical(term: &[char], aliases: &[(Text, Text)]) -> Text {
    let mut term = term.to_vec();
    for (local, value) in aliases {
        term = sub(&re(&format!(r"(?<![\w.>]){}\b", esc(local))), value, &term, 0);
    }
    let mut term: Text = term.into_iter().filter(|&c| !crate::scan::py_isspace(c)).collect();
    while term.first() == Some(&'(') && python_close(&term, 0, '(', ')') == Some(term.len() - 1) {
        term = term[1..term.len() - 1].to_vec();
    }
    // str.count('==') is non-overlapping from the left; split('==') likewise
    let mut parts: Vec<Text> = vec![vec![]];
    let mut k = 0;
    let mut count = 0;
    while k < term.len() {
        if term[k] == '=' && term.get(k + 1) == Some(&'=') {
            parts.push(vec![]);
            count += 1;
            k += 2;
        } else {
            parts.last_mut().unwrap().push(term[k]);
            k += 1;
        }
    }
    if count == 1 && !term.contains(&'&') && !term.contains(&'|') {
        parts.sort();
        let mut out = parts[0].clone();
        out.extend(cs("=="));
        out.extend_from_slice(&parts[1]);
        return out;
    }
    term
}

/// `variants(source, name)`; `None` answers `ni`.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let clean = &part.clean;
    let aliases = aliases(slice(clean, part.opening + 1, part.end));
    if re(&format!(r"\b{LABEL}\b")).search(clean, 0).is_some() {
        return Some(vec![]);
    }
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)|\b(?!sizeof\b)[A-Za-z_]\w*[ \t]*\(");
    let else_re = re(r"[ \t\n]*else\b[ \t\n]*");
    let mut out: Vec<(String, Text)> = vec![];
    for hit in finditer(&re(r"\bif[ \t\n]*\("), clean, part.opening + 1, part.end) {
        let mut arms: Vec<(usize, usize, usize, usize, usize)> = vec![];
        let mut at = hit[0].unwrap();
        let mut key: Option<Text> = None;
        loop {
            let Some(((cs_, ce), (bs, be), end)) = arm(clean, at) else { break };
            let Some(ts) = terms(slice(clean, cs_, ce)) else { break };
            if ts.len() < 2 {
                break;
            }
            let first = canonical(&ts[0], &aliases);
            match &key {
                None => key = Some(first),
                Some(k) => {
                    if first != *k || ts.iter().any(|t| effect.search(t, 0).is_some()) {
                        break;
                    }
                }
            }
            if effect.search(&ts[0], 0).is_some() {
                break;
            }
            arms.push((cs_, ce, bs, be, end));
            let Some(other) = else_re.match_at(clean, end) else { break };
            at = other[1].unwrap();
        }
        if arms.len() < 2 {
            continue;
        }
        let fin = arms.last().unwrap().4;
        let tail_start = else_re.match_at(clean, fin).map(|o| o[1].unwrap());
        let chain_end = match tail_start {
            Some(t) => statement_end(clean, t),
            None => Some(fin),
        };
        let Some(chain_end) = chain_end else { continue };
        let shared = terms(slice(source, arms[0].0, arms[0].1));
        let Some(shared) = shared else { continue };
        let mut pieces: Vec<Text> = vec![];
        for (index, (cs_, ce, bs, be, _)) in arms.iter().enumerate() {
            let ts = terms(slice(source, *cs_, *ce))?; // None: the Python raises TypeError
            let used: &[Text] = if index == 0 { &ts[1.min(ts.len())..] } else { &ts[..] };
            let mut condition: Text = vec![];
            for (n, t) in used.iter().enumerate() {
                if n > 0 {
                    condition.extend(cs(" && "));
                }
                condition.extend_from_slice(t);
            }
            let mut p = cs("if (");
            p.extend(condition);
            p.extend(cs(") {"));
            p.extend_from_slice(slice(source, *bs, *be));
            p.extend(cs(&format!(" goto {LABEL}; }}")));
            pieces.push(p);
        }
        let tail: Text = match tail_start {
            Some(t) => slice(source, t, chain_end).to_vec(),
            None => vec![],
        };
        let mut text = cs("{ if (");
        text.extend_from_slice(&shared[0]);
        text.extend(cs(") { "));
        for (n, p) in pieces.iter().enumerate() {
            if n > 0 {
                text.push(' ');
            }
            text.extend_from_slice(p);
        }
        text.extend(cs(" } "));
        text.extend(tail);
        text.extend(cs(&format!(" {LABEL}:; }}")));
        out.push((FAMILY.to_string(), edit(source, &[(hit[0].unwrap(), chain_end, text)])));
        if out.len() >= LIMIT {
            break;
        }
    }
    let mut result: Vec<(String, Text)> = vec![];
    for o in out {
        if !result.contains(&o) {
            result.push(o);
        }
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "else_if_guard_thread.variants" => match variants(&text(a[0]), &text(a[1])) {
            Some(r) => Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)]))),
            None => Some("ni".to_string()),
        },
        _ => None,
    }
}
