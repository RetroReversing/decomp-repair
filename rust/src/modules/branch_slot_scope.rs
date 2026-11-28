//! branch_slot_scope.py: a constant initializer pinned in front of a branch with a one-statement `do { } while (0)`.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "branch_slot_scope";
const LIMIT: usize = 16;
const ID: &str = r"[A-Za-z_]\w*";

fn re(s: &str, flags: u32) -> Regex {
    rx(&[&cs(s)], flags)
}

fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}

fn rstrip(t: &[char]) -> &[char] {
    &t[..t.iter().rposition(|&c| !py_isspace(c)).map_or(0, |p| p + 1)]
}

/// `_close(clean, start, left, right)`: one past the bracket that brings the depth back to zero, or `None`.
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

fn rfind(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn copy_re() -> Regex {
    re(&format!(r"({ID})\s*=\s*({ID})\s*;"), 0)
}

fn full(re: &Regex, t: &[char]) -> Option<Vec<Option<usize>>> {
    re.match_at(t, 0).filter(|c| c[1] == Some(t.len()))
}

/// `_preceding_copies(clean, lower, at)`: (start, end) of each plain `a = b;` statement standing directly before `at`.
fn preceding_copies(clean: &[char], lower: usize, at: usize) -> Vec<(usize, usize)> {
    let copy = copy_re();
    let mut found: Vec<(usize, usize)> = vec![];
    let mut end = at;
    loop {
        let text = rstrip(&clean[lower..end]);
        let cut = if text.is_empty() {
            0
        } else {
            (rfind(text, ';', text.len() - 1).max(rfind(text, '{', text.len())).max(rfind(text, '}', text.len()) ) + 1) as usize
        };
        let tail = &text[cut..];
        let hit = if text.last() == Some(&';') { full(&copy, strip(tail)) } else { None };
        let hit = match hit {
            Some(h) => h,
            None => return found,
        };
        let s = strip(tail);
        if s[hit[2].unwrap()..hit[3].unwrap()] == s[hit[4].unwrap()..hit[5].unwrap()] {
            return found;
        }
        let start = lower + cut + tail.len() - lstrip(tail).len();
        found.insert(0, (start, lower + text.len()));
        end = start;
    }
}

fn pad(source: &[char], at: usize) -> Text {
    let ls = rfind(source, '\n', at) + 1;
    let line = &source[ls as usize..at];
    if strip(line).is_empty() {
        line.to_vec()
    } else {
        line[..line.iter().position(|&c| !py_isspace(c)).unwrap_or(line.len())].to_vec()
    }
}

fn uses(text: &[char], name: &[char]) -> usize {
    let mut p = cs(r"(?<![\w.>])");
    p.extend(super::escape(name));
    p.extend(cs(r"\b"));
    rx(&[&p], 0).find_all(text).len()
}

/// `variants(source, name, arch='mips', asm='', header='')`: proposals; `asm` and `header` are unused by the Python.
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
    let closing = rfind(&clean, '}', end);
    let opening = match opening {
        Some(o) if closing >= o as isize => o,
        _ => return vec![],
    };
    let closing = closing as usize;
    if re(r"^\s*#", MULTILINE).search(&clean[start..end.min(clean.len())], 0).is_some() {
        return vec![];
    }
    let (init_re, effect, open_brace) = (re(&format!(r"\s*({ID})\s*=\s*([-+]?\s*(?:0[xX][0-9A-Fa-f]+|\d+)[uUlL]*)\s*;"), 0), re(r"\+\+|--|(?<![=!<>])=(?!=)|\w\s*\(", 0), re(r"\s*\{", 0));
    let copy = copy_re();
    let mut out: Vec<(Text, Text)> = vec![];
    for guard in re(r"\bif\s*\(", 0).find_all(&clean[opening..closing]) {
        let at = opening + guard[0].unwrap();
        let paren = opening + guard[1].unwrap() - 1;
        let paren_end = close(&clean, paren, '(', ')');
        let brace = paren_end.and_then(|p| open_brace.match_at(&clean, p));
        let brace_end = brace.as_ref().map(|b| b[1].unwrap());
        let body_end = brace_end.and_then(|b| close(&clean, b - 1, '{', '}'));
        let (init, body_end) = match (body_end, brace_end) {
            (Some(be), Some(b)) => match init_re.match_at(&clean, b) {
                Some(i) => (i, be),
                None => continue,
            },
            _ => continue,
        };
        let (brace_end, paren_end) = (brace_end.unwrap(), paren_end.unwrap());
        let condition = &clean[paren + 1..paren_end - 1];
        let variable = &clean[init[2].unwrap()..init[3].unwrap()];
        let mut outside = clean[opening + 1..brace_end].to_vec();
        outside.extend_from_slice(&clean[body_end.min(closing)..closing]);
        // clean[body_end:closing] is empty when body_end > closing
        let mut decl = cs(&format!(r"^[ \t]*(?:(?:unsigned|signed|register)\s+)*{ID}(?:\s+|\s*\*+\s*)"));
        decl.extend(variable.iter());
        decl.extend(cs(r"\s*;"));
        let declared = rx(&[&decl], MULTILINE).search(&outside, 0).is_some();
        if !declared || uses(&outside, variable) != 1 || effect.search(condition, 0).is_some() || uses(condition, variable) != 0 {
            continue;
        }
        let pad = pad(source, at);
        let literal: Text = clean[init[4].unwrap()..init[5].unwrap()].iter().copied().filter(|&c| !py_isspace(c)).collect();
        let variable = variable.to_vec();
        let mut scope = cs("do {\n");
        scope.extend(pad.iter());
        scope.extend(cs("    "));
        scope.extend(variable.iter());
        scope.extend(cs(" = "));
        scope.extend(literal);
        scope.extend(cs(";\n"));
        scope.extend(pad.iter());
        scope.extend(cs("} while (0);\n"));
        scope.extend(pad.iter());
        let copies = preceding_copies(&clean, opening + 1, at);
        for k in 0..=copies.len() {
            let sunk = &copies[copies.len() - k..];
            let mut skip = false;
            for &(a, b) in sunk {
                let hit = full(&copy, &clean[a..b]).expect("a copy statement");
                let target = clean[a + hit[2].unwrap()..a + hit[3].unwrap()].to_vec();
                if uses(condition, &target) != 0 || uses(&outside, &target) != 2 {
                    skip = true;
                }
            }
            if skip {
                continue;
            }
            let mut sunk_text = vec![];
            for &(a, b) in sunk {
                sunk_text.push('\n');
                sunk_text.extend(pad.iter());
                sunk_text.extend(cs("  "));
                sunk_text.extend_from_slice(&source[a..b]);
            }
            let mut edits: Vec<(usize, usize, Text)> = vec![(init[0].unwrap(), init[1].unwrap(), sunk_text), (at, at, scope.clone())];
            for &(a, b) in sunk {
                let rest = &clean[b.min(clean.len())..];
                edits.push((a, b + rest.len() - lstrip(rest).len(), vec![]));
            }
            edits.sort_by(|x, y| (y.0, y.1).cmp(&(x.0, x.1)));
            let mut new = source.to_vec();
            for (a, b, t) in edits {
                let a = a.min(new.len());
                let mut n = new[..a].to_vec();
                n.extend(t);
                n.extend_from_slice(&new[b.min(new.len()).max(0)..]);
                new = n;
            }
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
        "branch_slot_scope.variants" => {
            let arch = if a.len() > 2 { text(a[2]) } else { cs("mips") };
            Some(list(&variants(&text(a[0]), &text(a[1]), &arch), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}
