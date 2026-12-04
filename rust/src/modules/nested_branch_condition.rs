//! nested_branch_condition.py: an `if`/`else` whose two arms only test again and do the same thing, written as one
//! conditional condition. Complete for every argument (no keep-Python domain).
use super::csource::{blank, find};
use super::integer_repair_support::IDENT;
use super::pattern_repairs::{close, close_paren, negate, re};
use super::wave3_m_util::{grp, rfind_ch, strip, sub};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

fn full(p: &str) -> crate::pyre::Regex {
    re(&format!(r"(?:{p})\Z"))
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let b = b.min(t.len());
    let a = a.min(b);
    &t[a..b]
}

fn starts_at(t: &[char], at: usize, c: char) -> bool {
    t.get(at) == Some(&c)
}

fn skip(clean: &[char], at: usize) -> usize {
    let mut i = at.min(clean.len());
    while i < clean.len() && py_isspace(clean[i]) {
        i += 1;
    }
    i
}

/// `_statement`: `(condition, body, end)` of the `if` at `at` with no `else`.
fn statement(source: &[char], clean: &[char], at: usize) -> Option<(Text, Text, usize)> {
    if at > clean.len() {
        return None;
    }
    let head = re(r"if\s*\(").match_at(clean, at)?;
    let hend = head[1].unwrap();
    let shut = close_paren(clean, hend - 1).filter(|&p| p != 0)?;
    let condition = strip(sl(source, hend, shut - 1)).to_vec();
    let start = skip(clean, shut);
    let (end, body);
    if starts_at(clean, start, '{') {
        end = close(clean, start, '{', '}').filter(|&p| p != 0)?;
        body = sl(source, start + 1, end - 1).to_vec();
    } else {
        let lone = re(&format!(r"goto\s+{IDENT}\s*;")).match_at(clean, start)?;
        end = lone[1].unwrap();
        body = clean[lone[0].unwrap()..end].to_vec();
    }
    if re(r"\s*else\b").match_at(clean, end).is_some() {
        return None;
    }
    Some((condition, body, end))
}

/// `_arm`: `(condition, body, end)` of the inner `if` of an arm that starts at `at`.
fn arm(source: &[char], clean: &[char], at: usize) -> Option<(Text, Text, usize)> {
    if starts_at(clean, at, '{') {
        let end = close(clean, at, '{', '}').filter(|&p| p != 0)?;
        let inner = statement(source, clean, skip(clean, at + 1))?;
        if skip(clean, inner.2) != end - 1 {
            return None;
        }
        return Some((inner.0, inner.1, end));
    }
    statement(source, clean, at)
}

fn squeeze(body: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in body.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `_merged(clean, first, second)`: `None` is Python's `None`.
fn merged(clean: &[char], first: &[char], second: &[char]) -> Option<Text> {
    let sq = [squeeze(first), squeeze(second)];
    let hit_re = full(&format!(r"goto ({IDENT}) ?;"));
    for (jump, target, kept) in [(&sq[0], &sq[1], second), (&sq[1], &sq[0], first)] {
        let Some(hit) = hit_re.match_at(jump, 0) else { continue };
        let label = st(grp(jump, &hit, 1).unwrap());
        if re(&format!(r"{label} ?:(?!:)")).match_at(target, 0).is_none()
            || re(&format!(r"\bgoto\s+{label}\s*;")).find_all(clean).len() != 1
            || re(&format!(r"&&\s*{label}\b\s*[;,}})]")).search(clean, 0).is_some()
        {
            return None;
        }
        return Some(sub(&re(&format!(r"(?<![\w.>]){label}\s*:[ \t]*(?:\n[ \t]*)?")), &[], kept, 1));
    }
    if sq[0] != sq[1] || sq[0].is_empty() || re(&format!(r"(?:^|[;{{}}] ?){IDENT} ?:(?!:)")).search(&sq[0], 0).is_some() {
        return None;
    }
    Some(first.to_vec())
}

fn positive(condition: &[char]) -> (Text, bool) {
    if condition.first() == Some(&'!') {
        let rest = strip(&condition[1..]);
        if rest.first() == Some(&'(') && close_paren(rest, 0) == Some(rest.len()) {
            return (strip(&rest[1..rest.len() - 1]).to_vec(), true);
        }
    }
    (condition.to_vec(), false)
}

fn bare(text: &[char]) -> Text {
    let mut t = strip(text).to_vec();
    while t.first() == Some(&'(') && close_paren(&t, 0) == Some(t.len()) {
        t = strip(&t[1..t.len() - 1]).to_vec();
    }
    t
}

fn absolute(test: &[char], then: &[char], other: &[char]) -> Option<Text> {
    let bt = bare(test);
    let sign = full(&format!(r"({IDENT})\s*>=?\s*0(?:\.0*)?[fF]?")).match_at(&bt, 0).or_else(|| full(&format!(r"0(?:\.0*)?[fF]?\s*<=?\s*({IDENT})")).match_at(&bt, 0))?;
    let value = st(grp(&bt, &sign, 1).unwrap());
    let (bth, bo) = (bare(then), bare(other));
    let plain_m = full(&format!(r"{value}\s*(<=?)\s*([\w.+-]+)")).match_at(&bth, 0)?;
    let minus_m = full(&format!(r"(?:-\s*{value}|\(\s*-\s*{value}\s*\))\s*(<=?)\s*([\w.+-]+)")).match_at(&bo, 0)?;
    let (p1, p2) = (grp(&bth, &plain_m, 1).unwrap(), grp(&bth, &plain_m, 2).unwrap());
    let (m1, m2) = (grp(&bo, &minus_m, 1).unwrap(), grp(&bo, &minus_m, 2).unwrap());
    if p1 != m1 || p2 != m2 {
        return None;
    }
    Some(cs(&format!("(({}) ? {value} : -{value}) {} {}", st(&bt), st(p1), st(p2))))
}

type Site = (usize, usize, Text, Option<Text>);

fn sites(source: &[char], name: &[char]) -> Vec<Site> {
    let Some(span) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let mut out: Vec<Site> = vec![];
    let mut taken = span.0;
    let sep_chars = re(r"[?:;{}]");
    for hit in re(r"\bif\s*\(").find_all(sl(&clean, 0, span.1)) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        if hs < taken {
            continue;
        }
        let shut = close_paren(&clean, he - 1).filter(|&p| p != 0);
        let Some(shut) = shut else { continue };
        let start = skip(&clean, shut);
        if !starts_at(&clean, start, '{') {
            continue;
        }
        let Some(first) = arm(source, &clean, start) else { continue };
        let Some(other) = re(r"\s*else\b\s*").match_at(&clean, first.2) else { continue };
        let Some(second) = arm(source, &clean, other[1].unwrap()) else { continue };
        let Some(body) = merged(&clean, &first.1, &second.1) else { continue };
        let (test, swapped) = positive(strip(sl(source, he, shut - 1)));
        let (then, otherwise) = if swapped { (second.0.clone(), first.0.clone()) } else { (first.0.clone(), second.0.clone()) };
        let mut joined = test.clone();
        joined.extend_from_slice(&then);
        joined.extend_from_slice(&otherwise);
        if sep_chars.search(&blank(&joined), 0).is_some() {
            continue;
        }
        let line = rfind_ch(source, '\n', 0, hs).map_or(0, |p| p + 1);
        let margin: Text = source[line..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut block = cs("{\n");
        block.extend_from_slice(&margin);
        block.extend(cs("    "));
        block.extend_from_slice(strip(&body));
        block.push('\n');
        block.extend_from_slice(&margin);
        block.push('}');
        let mut ternary = cs("if ((");
        ternary.extend_from_slice(&test);
        ternary.extend(cs(") ? ("));
        ternary.extend_from_slice(&then);
        ternary.extend(cs(") : ("));
        ternary.extend_from_slice(&otherwise);
        ternary.extend(cs(")) "));
        ternary.extend_from_slice(&block);
        let mut value = absolute(&test, &then, &otherwise);
        if value.is_none() {
            if let Some(flipped) = negate(&test).filter(|f| !f.is_empty()) {
                value = absolute(&flipped, &otherwise, &then);
            }
        }
        let abs_text = value.map(|v| {
            let mut t = cs("if (");
            t.extend(v);
            t.extend(cs(") "));
            t.extend_from_slice(&block);
            t
        });
        out.push((hs, second.2, ternary, abs_text));
        taken = second.2;
    }
    out
}

fn apply(source: &[char], edits: &[(usize, usize, Text)]) -> Text {
    let mut e = edits.to_vec();
    e.sort();
    e.reverse();
    let mut text = source.to_vec();
    for (start, end, t) in e {
        let mut out = sl(&text, 0, start).to_vec();
        out.extend(t);
        out.extend_from_slice(if end <= text.len() { &text[end..] } else { &[] });
        text = out;
    }
    text
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let mut found = sites(source, name);
    found.truncate(6);
    if found.is_empty() {
        return vec![];
    }
    let mut children: Vec<Text> = vec![apply(source, &found.iter().map(|s| (s.0, s.1, s.2.clone())).collect::<Vec<_>>())];
    if found.iter().any(|s| s.3.is_some()) {
        children.push(apply(source, &found.iter().map(|s| (s.0, s.1, s.3.clone().unwrap_or_else(|| s.2.clone()))).collect::<Vec<_>>()));
    }
    if found.len() > 1 {
        for s in &found {
            children.push(apply(source, &[(s.0, s.1, s.2.clone())]));
        }
    }
    let mut uniq: Vec<Text> = vec![];
    for c in children {
        if !uniq.contains(&c) {
            uniq.push(c);
        }
    }
    uniq.into_iter().map(|t| ("nested_branch_condition".to_string(), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "nested_branch_condition.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
