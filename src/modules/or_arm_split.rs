//! or_arm_split.py: an `if (a || b)` written as two arms with the same body.
use super::c_scan::close;
use super::csource::{blank, find, strip};
use super::{cs, rx};

type Text = Vec<char>;

const LIMIT: usize = 16;
const PAIRED: usize = 5;
const BODY: usize = 400;

fn operands(condition: &[char]) -> Vec<(usize, usize)> {
    let (mut spans, mut depth, mut begin, mut at) = (vec![], 0i32, 0usize, 0usize);
    while at < condition.len() {
        let c = condition[at];
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        if depth == 0 && c == '|' && condition.get(at + 1) == Some(&'|') {
            spans.push((begin, at));
            begin = at + 2;
            at += 1;
        } else if depth == 0 && (c == '?' || c == ',') {
            return vec![];
        }
        at += 1;
    }
    if spans.is_empty() {
        return spans;
    }
    spans.push((begin, condition.len()));
    spans
}

pub(super) fn guarded_group(condition: &[char]) -> Option<(usize, usize, Vec<(usize, usize)>)> {
    let stripped = super::pattern_repairs::rstrip(condition);
    if stripped.last() != Some(&')') {
        return None;
    }
    let (mut depth, mut at, mut opened, mut guard) = (0i32, 0usize, None, None);
    while at < stripped.len() {
        let c = stripped[at];
        if depth == 0 && (condition[at..].starts_with(&['|', '|']) || c == '?' || c == ',') {
            return None;
        }
        if depth == 0 && condition[at..].starts_with(&['&', '&']) {
            guard = Some(at);
            opened = None;
            at += 2;
            continue;
        }
        if c == '(' && depth == 0 {
            if let Some(g) = guard {
                if strip(&stripped[g + 2..at]).is_empty() {
                    opened = Some(at);
                }
            }
        }
        depth += (c == '(' || c == '[') as i32 - (c == ')' || c == ']') as i32;
        if depth == 0 && c == ')' && opened.is_some() && at != stripped.len() - 1 {
            opened = None;
        }
        at += 1;
    }
    let (guard, opened) = (guard?, opened?);
    let spans = operands(&stripped[opened + 1..stripped.len() - 1]);
    if spans.is_empty() { None } else { Some((guard, opened + 1, spans)) }
}

type Site = (usize, usize, Text);

fn sites(source: &[char], clean: &[char], lo: usize, hi: usize) -> Vec<Site> {
    let kept = rx(&[&cs(r"\b(?:case|default|static)\b|\b[A-Za-z_]\w*\s*:(?!:)\s*[^;?]*;")], 0);
    let ifre = rx(&[&cs(r"\bif\s*\(")], 0);
    let mut out = vec![];
    let ct = &clean[..hi.min(clean.len())];
    let (mut pos, mut adv) = (lo, false);
    while let Some(m) = ifre.search_from(ct, pos, adv) {
        adv = m[0] == m[1];
        pos = m[1].unwrap();
        let (ms, me) = (m[0].unwrap(), m[1].unwrap());
        let end = match close(clean, me as isize - 1, &['('], &[')']) {
            Some(e) if e >= 0 => e as usize,
            _ => continue,
        };
        let rest = &clean[(end + 1).min(hi.min(clean.len()))..hi.min(clean.len())];
        let skip = rest.iter().position(|&c| !crate::scan::py_isspace(c)).unwrap_or(rest.len());
        let opening = end + 1 + skip;
        if clean.get(opening) != Some(&'{') {
            continue;
        }
        let tail = match close(clean, opening as isize, &['{'], &['}']) {
            Some(t) if t >= 0 => t as usize,
            _ => continue,
        };
        if tail - opening > BODY {
            continue;
        }
        if kept.search(&clean[..tail], opening).is_some() {
            continue;
        }
        let condition = &clean[me..end];
        let spans = operands(condition);
        let body = &source[opening..tail + 1];
        if !spans.is_empty() {
            let mut arms: Vec<Text> = vec![];
            for (a, b) in spans {
                let mut t = cs("if (");
                t.extend_from_slice(strip(&source[me + a..me + b]));
                t.extend(cs(") "));
                t.extend_from_slice(body);
                arms.push(t);
            }
            out.push((ms, tail + 1, arms.join(&cs(" else ")[..])));
            continue;
        }
        let Some((guard, base, spans)) = guarded_group(condition) else { continue };
        let after = super::pattern_repairs::lstrip(&clean[(tail + 1).min(hi.min(clean.len()))..hi.min(clean.len())]);
        if after.starts_with(&['e', 'l', 's', 'e']) {
            continue;
        }
        let mut arms: Vec<Text> = vec![];
        for (a, b) in spans {
            let mut t = cs("if (");
            t.extend_from_slice(strip(&source[me + base + a..me + base + b]));
            t.extend(cs(") "));
            t.extend_from_slice(body);
            arms.push(t);
        }
        let mut rep = cs("if (");
        rep.extend_from_slice(strip(&source[me..me + guard]));
        rep.extend(cs(") { "));
        rep.extend(arms.join(&cs(" else ")[..]));
        rep.extend(cs(" }"));
        out.push((ms, tail + 1, rep));
    }
    out
}

fn apply(source: &[char], picks: &[&Site]) -> Text {
    let mut s = source.to_vec();
    for (a, b, t) in picks.iter().rev() {
        let mut n = s[..*a].to_vec();
        n.extend_from_slice(t);
        n.extend_from_slice(&s[*b..]);
        s = n;
    }
    s
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if !source.windows(2).any(|w| w == ['|', '|']) {
        return vec![];
    }
    let clean = blank(source);
    let ss = sites(source, &clean, span.0, span.1);
    let mut apart: Vec<&Site> = vec![];
    for s in &ss {
        if apart.is_empty() || s.0 >= apart[apart.len() - 1].1 {
            apart.push(s);
        }
    }
    let mut picks: Vec<Vec<&Site>> = vec![];
    if apart.len() > 1 {
        picks.push(apart.clone());
    }
    for s in &ss {
        picks.push(vec![s]);
    }
    let head = &ss[..ss.len().min(PAIRED)];
    for i in 0..head.len() {
        for j in i + 1..head.len() {
            let pair = vec![&head[i], &head[j]];
            if head[i].1 <= head[j].0 && pair != apart {
                picks.push(pair);
            }
        }
    }
    picks.iter().take(LIMIT).map(|p| (cs("or_arm_split"), apply(source, p))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "or_arm_split.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
