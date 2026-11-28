//! arm_store_sink.py: a store before a branch pushed into both of its ways out, and the leave block's store order swapped.
use super::csource::{blank, find};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::HashSet;

type Text = Vec<char>;
const ID: &str = r"[A-Za-z_]\w*";
const STORE: &str = r"(\s*)([^=;{}()!<]+?)\s*(?<![<>!])=(?!=)\s*([^;{}]+);\s*";
const LEAVE: &str = r"\s*(?:goto\s+\w+|continue|break|return\b[^;]*)\s*;\s*";

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}
fn fullmatch(p: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    re(&format!(r"(?:{p})\Z"), 0).match_at(t, 0)
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn strip(t: &[char]) -> &[char] {
    let a = t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len());
    let b = t.iter().rposition(|&c| !py_isspace(c)).map_or(a, |i| i + 1);
    &t[a..b]
}
fn lstrip(t: &[char]) -> &[char] {
    &t[t.iter().position(|&c| !py_isspace(c)).unwrap_or(t.len())..]
}
fn indent(line: &[char]) -> usize {
    line.len() - lstrip(line).len()
}
fn pointer_store(lhs: &[char]) -> bool {
    lhs.windows(2).any(|w| w == ['-', '>']) || lhs.contains(&'[') || lstrip(lhs).first() == Some(&'*')
}
fn is_leave(line: &[char]) -> bool {
    let mut t = strip(line).to_vec();
    t.push(' ');
    fullmatch(LEAVE, &t).is_some()
}
fn reads(expr: &[char], lhs: &[char]) -> bool {
    match re(&format!(r"\s*\*?\s*\(?\s*({ID})"), 0).match_at(lhs, 0) {
        Some(b) => re(&format!(r"\b{}\b", gt(lhs, &b, 1).iter().collect::<String>()), 0).search(expr, 0).is_some(),
        None => false,
    }
}

/// `_sinks(text)`: `(store_line, if_line, close_line, end_line)` for each store that can go into both ways out.
fn sinks(text: &[Text]) -> Vec<(usize, usize, usize, usize)> {
    let mut found = vec![];
    for i in 0..text.len().saturating_sub(2) {
        let store = fullmatch(STORE, &text[i]);
        let branch = fullmatch(r"(\s*)if\s*\((.*)\)\s*\{\s*", &text[i + 1]);
        let (Some(store), Some(branch)) = (store, branch) else { continue };
        if !pointer_store(gt(&text[i], &store, 2)) || indent(&text[i + 1]) != indent(&text[i]) {
            continue;
        }
        let cond = gt(&text[i + 1], &branch, 2);
        if fullmatch(r"[\w\s!=<>()&|]+", cond).is_none()
            || re(r"\w\s*\(", 0).search(cond, 0).is_some()
            || cond.iter().any(|&c| c == '[' || c == '*')
        {
            continue;
        }
        if reads(cond, gt(&text[i], &store, 2)) {
            continue;
        }
        let ind = indent(&text[i]);
        let Some(close) = (i + 2..text.len()).find(|&j| strip(&text[j]) == ['}'] && indent(&text[j]) == ind) else { continue };
        if !is_leave(&text[close - 1]) || close - 1 <= i + 1 {
            continue;
        }
        let Some(end) = (close + 1..text.len()).find(|&j| !strip(&text[j]).is_empty() && indent(&text[j]) < ind) else { continue };
        if end - 1 <= close || !is_leave(&text[end - 1]) {
            continue;
        }
        if text[close + 1..end]
            .iter()
            .any(|r| fullmatch(r"\s*\w+:\s*;?\s*", r).is_some() || (indent(r) != ind && !strip(r).is_empty()))
        {
            continue;
        }
        found.push((i, i + 1, close, end));
    }
    found
}

/// `_swaps(text, globals_)`: lines `G = X;` whose next line is a store through a pointer and whose line after is a leave.
fn swaps(text: &[Text], globals: &HashSet<Text>) -> Vec<usize> {
    let mut found = vec![];
    for i in 0..text.len().saturating_sub(2) {
        let (Some(first), Some(second)) = (fullmatch(STORE, &text[i]), fullmatch(STORE, &text[i + 1])) else { continue };
        let flhs = strip(gt(&text[i], &first, 2));
        if !globals.contains(flhs) || !pointer_store(gt(&text[i + 1], &second, 2)) {
            continue;
        }
        if !is_leave(&text[i + 2]) || indent(&text[i]) != indent(&text[i + 1]) {
            continue;
        }
        let frhs = gt(&text[i], &first, 3);
        let srhs = gt(&text[i + 1], &second, 3);
        let lhs_s: String = escape(flhs).iter().collect();
        if re(r"->|\[|\*", 0).search(frhs, 0).is_some() || re(&format!(r"\b{lhs_s}\b"), 0).search(srhs, 0).is_some() {
            continue;
        }
        found.push(i);
    }
    found
}

fn join_lines(lines: &[Text]) -> Text {
    let mut out = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        out.extend(l);
    }
    out
}

/// `variants(source, name)`: `[(family, source)]`; None where the Python would raise (line counts that disagree).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(Text, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let Some(o) = clean[s0.min(clean.len())..s1.min(clean.len())].iter().position(|&c| c == '{') else { return Some(vec![]) };
    let opening = s0 + o;
    let mut depth = 0i64;
    let mut end = None;
    for i in opening..s1.min(clean.len()) {
        depth += (clean[i] == '{') as i64 - (clean[i] == '}') as i64;
        if depth == 0 {
            end = Some(i + 1);
            break;
        }
    }
    let end = match end {
        Some(e) => e,
        None => return Some(vec![]),
    };
    let globals: HashSet<Text> = re(&format!(r"^[ \t]*extern\s+[\w ]+?[\s*]+({ID})\s*;"), MULTILINE)
        .find_all(&clean[..opening])
        .iter()
        .map(|m| gt(&clean, m, 1).to_vec())
        .collect();
    let (head, body, tail) = (&source[..opening + 1], &source[opening + 1..end - 1], &source[end - 1..]);
    let lines: Vec<Text> = body.split(|&c| c == '\n').map(|l| l.to_vec()).collect();
    let comment = re(r"//.*|/\*.*?\*/", 0);
    let text: Vec<Text> = clean[opening + 1..end - 1]
        .split(|&c| c == '\n')
        .map(|line| {
            let mut out = vec![];
            let mut at = 0;
            for m in comment.find_all(line) {
                out.extend(&line[at..m[0].unwrap()]);
                at = m[1].unwrap();
            }
            out.extend(&line[at..]);
            out
        })
        .collect();
    if lines.len() != text.len() {
        return None;
    }
    let (sk, sw) = (sinks(&text), swaps(&text, &globals));
    let build = |use_sinks: &[(usize, usize, usize, usize)], use_swaps: &[usize]| -> Text {
        let mut out: Vec<Option<Text>> = lines.iter().cloned().map(Some).collect();
        for &i in use_swaps {
            out.swap(i, i + 1);
        }
        let mut sorted = use_sinks.to_vec();
        sorted.sort();
        for &(store, branch, close, _) in sorted.iter().rev() {
            let line = &lines[store];
            let arm = &lines[branch + 1];
            let at = (close + 1).min(out.len());
            out.insert(at, Some(line.clone()));
            let mut a = arm[..indent(arm)].to_vec();
            a.extend(lstrip(line));
            let at = (branch + 1).min(out.len());
            out.insert(at, Some(a));
            out[store] = None;
        }
        let kept: Vec<Text> = out.into_iter().flatten().collect();
        let mut r = head.to_vec();
        r.extend(join_lines(&kept));
        r.extend(tail);
        r
    };
    let mut result = vec![];
    if !sk.is_empty() {
        result.push((cs("arm_store_sink"), build(&sk[..1], &[])));
    }
    if !sw.is_empty() {
        result.push((cs("leave_store_swap"), build(&[], &sw)));
    }
    if !sk.is_empty() && !sw.is_empty() {
        result.push((cs("arm_store_sink_swap"), build(&sk[..1], &sw)));
    }
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, s, text, tuple};
    match name {
        "arm_store_sink.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            Some(v) => list(&v, |(f, t)| tuple(&[s(f), s(t)])),
            None => "ni".into(),
        }),
        _ => None,
    }
}
