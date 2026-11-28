//! switch_if_chain.py: a small `switch` of two or three single-label cases written as an `if` / `else if` chain.
use super::c_scan::close;
use super::csource::{blank, find};
use super::wave3_i_util::*;
use super::cs;
use crate::unicode::isalnum;

const LIMIT: usize = 8;
const CASES: usize = 3;

type Arm = (Option<Text>, Text);

fn arms(source: &[char], clean: &[char], opening: usize, end: usize) -> Option<Vec<Arm>> {
    let label_re = re(r"\b(?:case\s+(?P<value>-?\s*(?:0[xX][0-9a-fA-F]+|\d+|[A-Z_][A-Z0-9_]*))|(?P<default>default))\s*:", 0);
    let brk = re(r"\bbreak\s*;", 0);
    let jumps = re(r"\b(?:break|case|default|goto)\b|\b[A-Za-z_]\w*\s*:(?!:)\s*[;{]", 0);
    let mut depth: i64 = 0;
    let mut labels: Vec<Vec<Option<usize>>> = vec![];
    for at in opening + 1..end {
        depth += (clean[at] == '{') as i64 - (clean[at] == '}') as i64;
        if depth == 0 && !isalnum(clean[at - 1]) {
            if let Some(h) = label_re.match_at(clean, at) { labels.push(h); }
        }
    }
    if labels.is_empty() || !strip(sl(clean, opening + 1, labels[0][0].unwrap())).is_empty() { return None; }
    let mut out: Vec<Arm> = vec![];
    for (index, label) in labels.iter().enumerate() {
        let mut stop = if index + 1 < labels.len() { labels[index + 1][0].unwrap() } else { end };
        let mut begin = label[1].unwrap();
        let text = sl(clean, begin, stop);
        let stripped = strip(text);
        let mut braced = false;
        if stripped.first() == Some(&'{') {
            let idx = text.iter().position(|&c| c == '{').unwrap();
            let target = (begin + rstrip(text).len()) as isize - 1;
            braced = close(clean, (begin + idx) as isize, &['{'], &['}']) == Some(target);
        }
        if braced {
            let idx = text.iter().position(|&c| c == '{').unwrap();
            stop = begin + rstrip(text).len() - 1;
            begin = begin + idx + 1;
        }
        let mut body: Text = rstrip(sl(clean, begin, stop)).to_vec();
        let last = brk.find_all(&body).pop();
        match last {
            Some(l) if strip(from(&body, l[1].unwrap())).is_empty() => {
                body = rstrip(&body[..l[0].unwrap()]).to_vec();
            }
            _ => {
                if index + 1 < labels.len() { return None; }
            }
        }
        if jumps.search(&body, 0).is_some() { return None; }
        let value = if label[4].is_some() { None } else { Some(g(clean, label, 1).to_vec()) };
        out.push((value, strip(sl(source, begin, begin + body.len())).to_vec()));
    }
    let cases = out.iter().filter(|a| a.0.is_some()).count();
    if !(2..=CASES).contains(&cases) || out.iter().any(|(v, t)| v.is_some() && t.is_empty()) { return None; }
    if out[..out.len() - 1].iter().any(|a| a.0.is_none()) { return None; }
    Some(out)
}

fn sites(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<(usize, usize, Text)> {
    let switch = re(r"\bswitch\s*\(", 0);
    let value_re = re(r"\*?\s*[A-Za-z_]\w*(?:\s*(?:\.|->)\s*[A-Za-z_]\w*|\s*\[\s*\w+\s*\])*\Z", 0);
    let mut out = vec![];
    for hit in finditer(&switch, clean, lo, hi) {
        let (h0, h1) = (hit[0].unwrap(), hit[1].unwrap());
        let shut = match close(clean, h1 as isize - 1, &['('], &[')']) { Some(s) if s >= 0 => s as usize, _ => continue };
        let tail = sl(clean, shut + 1, hi);
        let opening = shut + 1 + tail.len() - lstrip(tail).len();
        let end = if opening < clean.len() && clean[opening] == '{' { close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1) } else { -1 };
        let value = strip(sl(clean, h1, shut));
        if end < 0 || value_re.match_at(value, 0).is_none() { continue; }
        let end = end as usize;
        let arms = match arms(source, clean, opening, end) { Some(a) if !a.is_empty() => a, _ => continue };
        let value = strip(sl(source, h1, shut)).to_vec();
        let parts: Vec<Text> = arms.iter().map(|(case, text)| match case {
            None => cat(&[&cs("{ "), text, &cs(" }")]),
            Some(c) => cat(&[&cs("if ("), &value, &cs(" == "), c, &cs(") { "), text, &cs(" }")]),
        }).collect();
        out.push((h0, end + 1, parts.join(&cs(" else ")[..])));
    }
    out
}

fn apply(source: &[char], picks: &[&(usize, usize, Text)]) -> Text {
    let mut s = source.to_vec();
    for (start, end, text) in picks.iter().rev() {
        s = cat(&[sl(&s, 0, *start), text, from(&s, *end)]);
    }
    s
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let sp = match find(source, name) { Some(s) => s, None => return vec![] };
    if find_sub(source, &cs("switch")).is_none() { return vec![]; }
    let clean = blank(source);
    let all = sites(source, &clean, sp.0, sp.1);
    let mut apart: Vec<&(usize, usize, Text)> = vec![];
    for site in &all {
        if apart.is_empty() || site.0 >= apart.last().unwrap().1 { apart.push(site); }
    }
    let mut picks: Vec<Vec<&(usize, usize, Text)>> = vec![];
    if apart.len() > 1 { picks.push(apart.clone()); }
    for site in &all { picks.push(vec![site]); }
    picks.iter().take(LIMIT).map(|p| (cs("switch_if_chain"), apply(source, p))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_if_chain.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
