//! condition_value_reuse.py: the second operand of `if (A && B)` carried by a dead integer local, `((v = B) != 0)`.
use super::csource::{blank, find, strip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "condition_value_reuse";
const LIMIT: usize = 12;
const ID: &str = r"[A-Za-z_]\w*";

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn close(clean: &[char], start: usize, left: char, right: char) -> Option<usize> {
    let mut depth = 0i64;
    for pos in start..clean.len() {
        depth += (clean[pos] == left) as i64 - (clean[pos] == right) as i64;
        if depth == 0 {
            return Some(pos + 1);
        }
    }
    None
}

fn split_and(condition: &[char]) -> Option<(&[char], &[char])> {
    let mut depth = 0i64;
    let mut cuts = vec![];
    for (at, &ch) in condition.iter().enumerate() {
        depth += (ch == '(' || ch == '[') as i64;
        depth -= (ch == ')' || ch == ']') as i64;
        if depth == 0 && condition[at..].starts_with(&['&', '&']) {
            cuts.push(at);
        }
    }
    if cuts.len() != 1 {
        return None;
    }
    Some((&condition[..cuts[0]], &condition[cuts[0] + 2..]))
}

fn loop_around(clean: &[char], opening: usize, at: usize) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize)> = None;
    let keyword = re(r"\b(do|while|for)\b", 0);
    let lead_re = re(r"\s*\(", 0);
    let brace_re = re(r"\s*\{", 0);
    for m in keyword.find_all(&clean[opening..at]) {
        let mut pos = opening + m[1].unwrap();
        let is_do = clean[opening + m[2].unwrap()..opening + m[3].unwrap()] == cs("do")[..];
        if !is_do {
            let end_paren = lead_re.match_at(clean, pos).and_then(|l| close(clean, l[1].unwrap() - 1, '(', ')'));
            match end_paren {
                Some(e) => pos = e,
                None => continue,
            }
        }
        let brace = match brace_re.match_at(clean, pos) {
            Some(b) => b,
            None => continue,
        };
        let start = brace[1].unwrap() - 1;
        if let Some(end) = close(clean, start, '{', '}') {
            if start < at && at < end && best.map_or(true, |b| start > b.0) {
                best = Some((start, end));
            }
        }
    }
    best
}

fn mentions(text: &[char], name: &[char]) -> Vec<usize> {
    let mut p = cs(r"(?<![\w.>])");
    p.extend(escape(name));
    p.extend(cs(r"\b"));
    rx(&[&p], 0).find_all(text).iter().map(|m| m[0].unwrap()).collect()
}

/// `variants(source, name, arch='mips')`: [(family, child)].
pub fn variants(source: &[char], name: &[char], arch: &[char]) -> Vec<(Text, Text)> {
    if arch != cs("mips") {
        return vec![];
    }
    let (start, end) = match find(source, name) {
        Some(s) => s,
        None => return vec![],
    };
    let clean = blank(source);
    let opening = (start..end.min(clean.len())).find(|&i| clean[i] == '{');
    let closing = (0..end.min(clean.len())).rev().find(|&i| clean[i] == '}').map_or(-1, |i| i as isize);
    let opening = match opening {
        Some(o) if closing >= o as isize => o,
        _ => return vec![],
    };
    let closing = closing as usize;
    if re(r"^\s*#", MULTILINE).search(&clean[start..end.min(clean.len())], 0).is_some() {
        return vec![];
    }
    let body = &clean[opening..closing];
    let int = r"(?:(?:unsigned|signed|register)\s+)*(?:u8|s8|u16|s16|u32|s32|int|long|short|char|unsigned)";
    let locals: Vec<Text> = re(&format!(r"^[ \t]*{int}[ \t]+({ID})[ \t]*;"), MULTILINE)
        .find_all(body)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let effect = re(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(", 0);
    let assign = re(r"\s*=(?!=)", 0);
    let mut out: Vec<(Text, Text)> = vec![];
    for guard in re(r"\bif\s*\(", 0).find_all(body) {
        let at = opening + guard[0].unwrap();
        let paren = opening + guard[1].unwrap() - 1;
        let paren_end = match close(&clean, paren, '(', ')') {
            Some(p) => p,
            None => continue,
        };
        let condition = &clean[paren + 1..paren_end - 1];
        let (left, right) = match split_and(condition) {
            Some(p) => p,
            None => continue,
        };
        if effect.search(left, 0).is_some() || effect.search(right, 0).is_some() {
            continue;
        }
        let lp = loop_around(&clean, opening, at).unwrap_or((opening, closing));
        let right_start = paren + 1 + left.len() + 2;
        let right_end = paren_end - 1;
        let mut candidates: Vec<(isize, Text)> = vec![];
        for v in &locals {
            let places: Vec<usize> = mentions(&clean[opening..closing], v).iter().map(|p| opening + p).collect();
            let mut word = cs(r"\b");
            word.extend(v.iter());
            word.extend(cs(r"\b"));
            if places.iter().any(|&p| lp.0 <= p && p < lp.1) || rx(&[&word], 0).search(condition, 0).is_some() {
                continue;
            }
            if let Some(&first) = places.iter().find(|&&p| p >= lp.1) {
                let tail = &clean[(first + v.len()).min(clean.len())..];
                if assign.match_at(tail, 0).is_none() {
                    continue;
                }
            }
            let before = places.iter().filter(|&&p| p < lp.0).max();
            candidates.push((before.map_or(-1, |&p| p as isize), v.clone()));
        }
        candidates.sort();
        candidates.reverse();
        for (_, v) in candidates {
            let right_text = &source[right_start.min(source.len())..right_end.min(source.len()).max(right_start.min(source.len()))];
            let lead = right_text.len() - lstrip(right_text).len();
            let mut value = strip(right_text).to_vec();
            if value.first() == Some(&'(') && close(&value, 0, '(', ')') == Some(value.len()) {
                value = strip(&value[1..value.len() - 1]).to_vec();
            }
            let mut new = source[..(right_start + lead).min(source.len())].to_vec();
            new.extend(cs("(("));
            new.extend(v.iter());
            new.extend(cs(" = "));
            new.extend(value);
            new.extend(cs(") != 0)"));
            new.extend_from_slice(&source[right_end.min(source.len())..]);
            out.push((cs(FAMILY), new));
        }
    }
    let mut seen: Vec<Text> = vec![];
    let mut unique = vec![];
    for item in out {
        if !seen.contains(&item.1) && item.1 != source {
            seen.push(item.1.clone());
            unique.push(item);
        }
    }
    unique.truncate(LIMIT);
    unique
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "condition_value_reuse.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            Some(list(&variants(&text(a[0]), &text(a[1]), &arch), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
