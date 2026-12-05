//! discarded_result_void.py: a callee m2c declared as returning a word whose result is never used, declared `void`.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "discarded_result_void";
const IDENT: &str = r"[A-Za-z_]\w*";

fn re(s: &str) -> Regex {
    rx(&[&cs(s)], 0)
}

fn closing(text: &[char], opening: usize) -> Option<usize> {
    let mut depth = 0i32;
    for at in opening..text.len() {
        if text[at] == '(' {
            depth += 1;
        } else if text[at] == ')' {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn rstrip(t: &[char]) -> &[char] {
    &t[..t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)]
}

fn after_condition(before: &[char], condition: &Regex) -> bool {
    let before = rstrip(before);
    if before.last() != Some(&')') {
        return false;
    }
    let mut depth = 0i32;
    for at in (0..before.len()).rev() {
        if before[at] == ')' {
            depth += 1;
        } else if before[at] == '(' {
            depth -= 1;
            if depth == 0 {
                return condition.search(&before[..at], 0).is_some();
            }
        }
    }
    false
}

fn discarded(body: &[char], name: &str, start: &Regex, condition: &Regex) -> bool {
    let mentions = re(&format!(r"(?<![\w.>])\b{name}\b")).find_all(body);
    for m in &mentions {
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let rest = &body[me..];
        if lstrip(rest).first() != Some(&'(') {
            return false;
        }
        let idx = rest.iter().position(|&c| c == '(').unwrap();
        let end = closing(body, me + idx);
        let before = &body[..ms];
        let end = match end {
            Some(e) => e,
            None => return false,
        };
        if lstrip(&body[end + 1..]).first() != Some(&';') || !(start.search(before, 0).is_some() || after_condition(before, condition)) {
            return false;
        }
    }
    !mentions.is_empty()
}

/// `variants(source, name, header='')`: [(family, child)].
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let span = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let n = clean.len();
    // clean[clean.find('{', span[0], span[1]):span[1]]: a missing brace is -1, read as the last character
    let from = (span.0..span.1.min(n)).find(|&i| clean[i] == '{').unwrap_or(n.saturating_sub(1));
    let body: &[char] = if from < span.1.min(n) { &clean[from..span.1.min(n)] } else { &[] };
    let shared = blank(header);
    let proto = rx(
        &[&cs(&format!(
            r"^[ \t]*(?:extern[ \t]+)?(?P<kind>M2C_UNK(?:32)?|s32|u32|int)[ \t]+(?P<name>{IDENT})[ \t]*\([^;{{]*\)[ \t]*;"
        ))],
        MULTILINE,
    );
    let start = re(r"(?:[;{}]|\belse|\bdo)\s*$");
    let condition = re(r"\b(?:if|while|for|switch)\s*$");
    let mut found: Vec<(Text, (usize, usize))> = vec![];
    for m in proto.find_all(&clean[..span.0]) {
        let callee = clean[m[4].unwrap()..m[5].unwrap()].to_vec();
        let cn: String = callee.iter().collect();
        if callee != name && re(&format!(r"\b{cn}\b")).search(&shared, 0).is_none() && discarded(body, &cn, &start, &condition) {
            let kind = (m[2].unwrap(), m[3].unwrap());
            match found.iter().position(|f| f.0 == callee) {
                Some(i) => found[i].1 = kind,
                None => found.push((callee, kind)),
            }
        }
    }
    let mut groups: Vec<Vec<usize>> = (0..found.len()).map(|i| vec![i]).collect();
    if found.len() > 1 {
        groups.push((0..found.len()).collect());
    }
    let mut result = vec![];
    for g in groups {
        let mut text = source.to_vec();
        let mut spans: Vec<(usize, usize)> = g.iter().map(|&i| found[i].1).collect();
        spans.sort();
        spans.reverse();
        for (s, e) in spans {
            let mut t = text[..s].to_vec();
            t.extend(cs("void"));
            t.extend_from_slice(&text[e..]);
            text = t;
        }
        result.push((cs(FAMILY), text));
    }
    result
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "discarded_result_void.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
