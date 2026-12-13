//! frame_slot_read_back.py: a temporary stored into a local array's element, read back later as that element.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::Regex;

type Text = Vec<char>;

const FAMILY: &str = "frame_slot_read_back";
const ID: &str = r"[A-Za-z_]\w*";
const NUM: &str = r"(?:0[xX][0-9A-Fa-f]+|\d+)";
const LIMIT: usize = 8;

fn group(t: &[char], c: &[Option<usize>], n: usize) -> Text {
    t[c[2 * n].unwrap()..c[2 * n + 1].unwrap()].to_vec()
}

fn re(s: &str) -> Regex {
    rx(&[&cs(s)], 0)
}

fn body(source: &[char], name: &[char]) -> Option<(usize, usize)> {
    let span = find(source, name)?;
    let clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let mut depth = 0i32;
    for i in opening..span.1.min(clean.len()) {
        depth += (clean[i] == '{') as i32 - (clean[i] == '}') as i32;
        if depth == 0 {
            return Some((opening, i + 1));
        }
    }
    None
}

fn writes(line: &[char], name: &str) -> bool {
    re(&format!(r"(?<![\w.>])\b{name}\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)")).search(line, 0).is_some()
        || re(&format!(r"(?:\+\+|--)\s*{name}\b|\b{name}\s*(?:\+\+|--)")).search(line, 0).is_some()
        || re(&format!(r"(?:^|[(,=;{{!~?:]|\breturn)\s*&\s*{name}\b")).search(line, 0).is_some()
}

/// `variants(source, name)`: [(family, child)].
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let (opening, end) = match body(source, name) {
        Some(p) => p,
        None => return vec![],
    };
    let head = &source[..opening + 1];
    let tail = &source[end - 1..];
    let lines: Vec<Text> = source[opening + 1..end - 1].split(|&c| c == '\n').map(|x| x.to_vec()).collect();
    let decl = re(&format!(r"\s*(?!return\b|goto\b|case\b)(?:{ID}\s+)+({ID})\s*\[\s*{NUM}?\s*\]\s*;\s*\Z"));
    let mut arrays: Vec<Text> = vec![];
    for line in &lines {
        if let Some(m) = decl.match_at(line, 0) {
            let a = group(line, &m, 1);
            if !arrays.contains(&a) {
                arrays.push(a);
            }
        }
    }
    if arrays.is_empty() {
        return vec![];
    }
    let slot = re(&format!(r"\s*({ID})\s*\[\s*({NUM})\s*\]\s*=\s*({ID})\s*;\s*\Z"));
    let mut out = vec![];
    for (at, line) in lines.iter().enumerate() {
        let m = match slot.match_at(line, 0) {
            Some(m) => m,
            None => continue,
        };
        let (a, n, t) = (group(line, &m, 1), group(line, &m, 2), group(line, &m, 3));
        if !arrays.contains(&a) || arrays.contains(&t) {
            continue;
        }
        let ts: String = t.iter().collect();
        let as_: String = a.iter().collect();
        let ns: String = n.iter().collect();
        let wr: Vec<usize> = (0..lines.len()).filter(|&i| writes(&lines[i], &ts)).collect();
        if wr.len() != 1 || wr[0] >= at {
            continue;
        }
        let mut element = a.clone();
        element.push('[');
        element.extend_from_slice(&n);
        element.push(']');
        let word = re(&format!(r"\b{ts}\b"));
        let later: Vec<usize> = (at + 1..lines.len()).filter(|&i| word.search(&lines[i], 0).is_some()).collect();
        let store = re(&format!(r"\b{as_}\s*\[\s*{ns}\s*\]\s*(?:[-+*/&|^%]|<<|>>)?=(?!=)|(?&)\s*{as_}\b"));
        if later.is_empty() || (at + 1..=*later.last().unwrap()).any(|i| store.search(&lines[i], 0).is_some()) {
            continue;
        }
        let mut choices: Vec<Vec<usize>> = later.iter().map(|&i| vec![i]).collect();
        if later.len() > 1 {
            choices.push(later.clone());
        }
        for chosen in choices {
            let mut new = lines.clone();
            for &i in &chosen {
                let mut o = vec![];
                let mut p = 0;
                for m in word.find_all(&new[i]) {
                    o.extend_from_slice(&new[i][p..m[0].unwrap()]);
                    o.extend_from_slice(&element);
                    p = m[1].unwrap();
                }
                o.extend_from_slice(&new[i][p..]);
                new[i] = o;
            }
            let mut child = head.to_vec();
            child.extend(new.join(&'\n'));
            child.extend_from_slice(tail);
            out.push((cs(FAMILY), child));
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_slot_read_back.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
