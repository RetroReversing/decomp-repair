//! switch_tail_arm_order.py: the statements after a switch that ends a `void` function, written in each arm that breaks to
//! them, and the arms reordered. `variants(source, name)`.
use super::csource::{blank, find};
use super::pattern_repairs::{close, close_paren, finditer, re, slice};
use super::wave3_m_util::{lstrip, rstrip, strip};
use super::escape;

type Text = Vec<char>;
const FAMILY: &str = "switch_tail_arm_order";
const MAX_ARMS: usize = 4;
const MAX_TAIL: usize = 4;

fn count(t: &[char], ch: char, a: usize, b: usize) -> isize {
    slice(t, a, b).iter().filter(|&&c| c == ch).count() as isize
}
fn rfind(t: &[char], ch: char, hi: usize) -> usize {
    t[..hi.min(t.len())].iter().rposition(|&c| c == ch).map_or(0, |i| i + 1)
}

/// `_labels(body, start, end)`: (start, end) of the labels of the switch whose braces hold `body[start:end]`.
fn labels(body: &[char], start: usize, end: usize) -> Vec<(usize, usize)> {
    let mut found = vec![];
    let (mut depth, mut at) = (0isize, start);
    if start > end {
        return found;
    }
    let label = re(r"(?:case\b[^:;{}]*|default\s*):");
    for l in finditer(&label, body, start, end) {
        let ls = l[0].unwrap();
        depth += count(body, '{', at, ls) - count(body, '}', at, ls);
        at = ls;
        if depth == 0 {
            found.push((ls, l[1].unwrap()));
        }
    }
    found
}

fn permutations(items: &[usize]) -> Vec<Vec<usize>> {
    if items.len() <= 1 {
        return vec![items.to_vec()];
    }
    let mut out = vec![];
    for i in 0..items.len() {
        let mut rest = items.to_vec();
        let head = rest.remove(i);
        for mut p in permutations(&rest) {
            p.insert(0, head);
            out.push(p);
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some((s0, s1)) = find(source, name) else { return vec![] };
    let pat = format!(r"\bvoid\s+{}\s*\(", String::from_iter(escape(name)));
    if re(&pat).search(source, 0).is_none() {
        return vec![];
    }
    let body = blank(source);
    let hi = s1.min(body.len());
    let opening = (s0..hi).find(|&i| body[i] == '{');
    let end = opening.and_then(|o| close(&body, o, '{', '}'));
    let (Some(opening), Some(end)) = (opening, end) else { return vec![] };
    let inner = slice(&body, opening, end);
    let Some(sw) = re(r"\bswitch\s*\(").search(inner, 0) else { return vec![] };
    let paren = opening + sw[1].unwrap() - 1;
    let after = close_paren(&body, paren);
    let first = after.and_then(|a| body[a..].iter().position(|&c| c == '{').map(|p| p + a));
    let last = first.and_then(|f| close(&body, f, '{', '}'));
    let (Some(first), Some(last)) = (first, last) else { return vec![] };
    let tail = slice(&body, last, end - 1);
    let tail_bad = re(r"[{}:?#]|\b(?:if|for|while|do|goto|switch|return|break|continue|case|else)\b");
    if strip(tail).is_empty()
        || rstrip(tail).last() != Some(&';')
        || tail.iter().filter(|&&c| c == ';').count() > MAX_TAIL
        || tail_bad.search(tail, 0).is_some()
    {
        return vec![];
    }
    let lines: Vec<Text> = slice(source, last, end - 1)
        .split(|&c| c == '\n')
        .map(|l| strip(l).to_vec())
        .filter(|l| !l.is_empty())
        .collect();
    let lab = labels(&body, first + 1, last - 1);
    if lab.is_empty() {
        return vec![];
    }
    let mid = slice(&body, first + 1, last - 1);
    if lab[0].0 != first + 1 + mid.len() - lstrip(mid).len() {
        return vec![];
    }
    let starts: Vec<usize> = lab.iter().map(|l| rfind(source, '\n', l.0)).collect();
    let stop = rfind(source, '\n', last - 1);
    let mut arms: Vec<(usize, usize, bool)> = vec![];
    let mut group: Option<usize> = None;
    for (k, l) in lab.iter().enumerate() {
        let g = *group.get_or_insert(starts[k]);
        let until = if k + 1 < lab.len() { starts[k + 1] } else { stop };
        if strip(slice(&body, l.1, until)).is_empty() {
            continue;
        }
        let is_default = lab.iter().any(|h| g <= h.0 && h.0 < until && body[h.0..].starts_with(&['d', 'e', 'f', 'a', 'u', 'l', 't']));
        arms.push((g, until, is_default));
        group = None;
    }
    let end_re = re(r"(?:\bbreak|\breturn)\s*;\s*$");
    if group.is_some()
        || !arms.iter().any(|a| a.2)
        || end_re.search(slice(&body, arms.last().unwrap().0, arms.last().unwrap().1), 0).is_none()
    {
        return vec![];
    }
    let brk = re(r"\bbreak\s*;\s*$");
    let (mut texts, mut breaks, mut closed): (Vec<Text>, usize, bool) = (vec![], 0, true);
    for &(start, until, _) in &arms {
        let clean = slice(&body, start, until);
        let mut text = slice(source, start, until).to_vec();
        if let Some(ending) = brk.search(clean, 0) {
            let es = ending[0].unwrap();
            let line = rfind(&text, '\n', es);
            if !strip(&text[line..es]).is_empty() {
                return vec![];
            }
            let indent = text[line..es].to_vec();
            let mut t = text[..line].to_vec();
            for each in &lines {
                t.extend_from_slice(&indent);
                t.extend_from_slice(each);
                t.push('\n');
            }
            t.extend_from_slice(&text[line..]);
            text = t;
            breaks += 1;
        }
        closed = closed && end_re.search(clean, 0).is_some();
        texts.push(text);
    }
    if breaks < 1 || re(r"\bbreak\s*;").find_all(slice(&body, first, last)).len() != breaks {
        return vec![];
    }
    let head = &source[..starts[0]];
    let mut rest: Text = slice(source, stop, last).to_vec();
    rest.push('\n');
    rest.extend_from_slice(&source[end - 1..]);
    let join = |order: &[usize], tailtext: Option<&Text>| -> Text {
        let mut t = head.to_vec();
        for &k in order {
            t.extend_from_slice(&texts[k]);
        }
        if let Some(x) = tailtext {
            t.extend_from_slice(x);
        }
        t.extend_from_slice(&rest);
        t
    };
    let all: Vec<usize> = (0..texts.len()).collect();
    let mut out = vec![(FAMILY.to_string(), join(&all, None))];
    let movable: Vec<usize> = arms.iter().enumerate().filter(|(_, a)| !a.2).map(|(k, _)| k).collect();
    if closed && movable.len() > 1 && movable.len() <= MAX_ARMS && arms.last().unwrap().2 {
        for order in permutations(&movable) {
            if order != movable {
                out.push((FAMILY.to_string(), join(&order, Some(texts.last().unwrap()))));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "switch_tail_arm_order.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| {
            tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])
        })),
        _ => None,
    }
}
