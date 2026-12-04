//! goto_found_walk.py: m2c's list search whose found node is handled in the other arm of the first test, written as the
//! walk it was. `variants(source, name)` answers `(family, new_source)` pairs, at most `LIMIT`.
use super::csource::{blank, find, splitlines, strip};
use super::pattern_repairs::close;
use super::wave3_m_util::{finditer, fullmatch, sub};
use super::{cs, escape, rx};
use crate::pyre::Regex;
use crate::scan::py_isspace;

type Text = Vec<char>;
const FAMILY: &str = "goto_found_walk";
const LIMIT: usize = 4;
const NIL: &str = r"(?:NULL|0)";

fn re(p: &str) -> Regex {
    rx(&[&cs(p)], 0)
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &t[0..0] } else { &t[a..b] }
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn if_re() -> Regex {
    re(r"(?<![\w])if\s*\(")
}
/// `re.match(pattern, text)` then the end of the match.
fn label_at(t: &[char]) -> Option<(Text, usize)> {
    let m = re(r"\s*([A-Za-z_]\w*)\s*:(?!:)").match_at(t, 0)?;
    Some((t[m[2].unwrap()..m[3].unwrap()].to_vec(), m[1].unwrap()))
}

/// `_arm`: (inside start, inside end, end) of the braced block opening at `brace`.
fn arm(clean: &[char], brace: usize) -> Option<(usize, usize, usize)> {
    if clean.get(brace) != Some(&'{') {
        return None;
    }
    let end = close(clean, brace, '{', '}')?;
    Some((brace + 1, end - 1, end))
}

fn skip(clean: &[char], index: usize) -> usize {
    if index >= clean.len() {
        return clean.len();
    }
    let mut i = index;
    while i < clean.len() && py_isspace(clean[i]) {
        i += 1;
    }
    i
}

type IfAt = ((usize, usize), (usize, usize, usize));
fn if_at(clean: &[char], m: &[Option<usize>]) -> Option<IfAt> {
    let end = m[1].unwrap();
    let after = close(clean, end - 1, '(', ')')?;
    let block = arm(clean, skip(clean, after))?;
    Some(((end, after - 1), block))
}

fn squash(t: &[char]) -> Text {
    sub(&re(r"\s+"), &[], t, 0)
}

fn negated(first: &[char], second: &[char]) -> bool {
    let (left, right) = (squash(first), squash(second));
    let marks = re(r"==|!=").find_all(&left);
    if marks.len() != 1 {
        return false;
    }
    let (s, e) = (marks[0][0].unwrap(), marks[0][1].unwrap());
    let opposite = if left[s] == '=' { '!' } else { '=' };
    let mut want = left[..s].to_vec();
    want.push(opposite);
    want.push('=');
    want.extend_from_slice(&left[e..]);
    right == want
}

fn ends_function(clean: &[char], mut index: usize) -> bool {
    let other = re(r"else\b\s*(?:if\b\s*)?");
    loop {
        index = skip(clean, index);
        if index >= clean.len() {
            return true;
        }
        if clean[index] == '}' {
            index += 1;
            continue;
        }
        let Some(m) = other.match_at(clean, index) else { return false };
        index = m[1].unwrap();
        if clean.get(index) == Some(&'(') {
            match close(clean, index, '(', ')') {
                None => return false,
                Some(i) => index = skip(clean, i),
            }
        }
        match arm(clean, index) {
            None => return false,
            Some(a) => index = a.2,
        }
    }
}

fn pat(parts: &[&str], t: &[char]) -> bool {
    let p: Vec<Text> = parts.iter().map(|x| cs(x)).collect();
    let r: Vec<&[char]> = p.iter().map(|x| x.as_slice()).collect();
    fullmatch(&r, 0, t).is_some()
}

fn rewrite(body: &[char], clean: &[char], m: &[Option<usize>]) -> Option<Vec<Text>> {
    let ((c0, c1), (a, b, end)) = if_at(clean, m)?;
    let other = re(r"\s*else\s*").match_at(clean, end)?;
    let (f0, f1, finish) = arm(clean, other[1].unwrap())?;
    let (found_name, found_end) = label_at(sl(clean, f0, f1))?;
    let (loop_name, loop_end) = label_at(sl(clean, a, b))?;
    let (found_name, loop_name) = (st(&found_name), st(&loop_name));
    let start = a + loop_end;
    let guard = re(r"(?<![\w])if\s*\(").search(&clean[..b.min(clean.len())], start)?;
    let guard_start = guard[0].unwrap();
    let step = strip(sl(body, start, guard_start)).to_vec();
    if step.is_empty() || !pat(&[r"(?:\s*[A-Za-z_]\w*\s*=(?!=)[^;{}]*;)+\s*"], &blank(&step)) {
        return None;
    }
    let walker = {
        let bs = blank(&step);
        let all = re(r"([A-Za-z_]\w*)\s*=(?!=)").find_all(&bs);
        let l = all.last()?;
        st(&bs[l[2].unwrap()..l[3].unwrap()])
    };
    let inner = if_at(clean, &guard)?;
    if !strip(sl(clean, inner.1 .2, b)).is_empty() {
        return None;
    }
    let ((g0, g1), (i0, i1, _)) = inner;
    if !pat(&[&format!(r"\s*{walker}\s*!=\s*{NIL}\s*")], sl(clean, g0, g1)) {
        return None;
    }
    let test = re(r"(?<![\w])if\s*\(").search(&clean[..i1.min(clean.len())], i0)?;
    if !strip(sl(clean, i0, test[0].unwrap())).is_empty() {
        return None;
    }
    let ((t0, t1), (j0, j1, jump_end)) = if_at(clean, &test)?;
    if !pat(&[&format!(r"\s*goto\s+{found_name}\s*;\s*")], sl(clean, j0, j1))
        || !pat(&[&format!(r"\s*goto\s+{loop_name}\s*;\s*")], sl(clean, jump_end, i1))
        || !negated(sl(body, c0, c1), sl(body, t0, t1))
    {
        return None;
    }
    for label in [&found_name, &loop_name] {
        if re(&format!(r"\bgoto\s+{label}\b")).find_all(clean).len() != 1 {
            return None;
        }
    }
    let work = sl(body, f0 + found_end, f1).to_vec();
    if re(r"(?<![?\w])\b[A-Za-z_]\w*\s*:(?!:)|\b(?:case|default)\b").search(&blank(&work), 0).is_some() {
        return None;
    }
    let ms = m[0].unwrap();
    let mut indent: Text = {
        let line = (0..ms).rev().find(|&i| body[i] == '\n').map_or(0, |p| p + 1);
        body[line..ms].to_vec()
    };
    if !strip(&indent).is_empty() {
        indent.clear();
    }
    let done = format!("{found_name}_done");
    let esc_done = st(&escape(&cs(&done)));
    if re(&format!(r"\b{esc_done}\b")).search(clean, 0).is_some() {
        return None;
    }
    let mut leaves = vec![format!("goto {done};")];
    let returns = re(r"[^{;]*\bvoid\s+(?!\*)").match_at(clean, 0).is_some()
        && re(r"\b(?:for|while|do|switch)\b").search(&clean[..ms], 0).is_none()
        && ends_function(clean, finish);
    if returns {
        leaves.insert(0, "return;".to_string());
    }
    let pad: Text = indent.iter().copied().chain("    ".chars()).collect();
    let mut texts = vec![];
    for leave in leaves {
        let mut lines: Vec<Text> = vec![];
        let mut first = cs("while (");
        first.extend_from_slice(strip(sl(body, c0, c1)));
        first.extend(cs(") {"));
        lines.push(first);
        for line in splitlines(&step) {
            lines.push(pad.iter().copied().chain(strip(line).iter().copied()).collect());
        }
        lines.push(pad.iter().copied().chain(cs(&format!("if ({walker} == NULL) {{"))).collect());
        lines.push(pad.iter().copied().chain(cs(&format!("    {leave}"))).collect());
        lines.push(pad.iter().copied().chain(cs("}")).collect());
        lines.push(indent.iter().copied().chain(cs("}")).collect());
        for line in splitlines(strip(&work)) {
            lines.push(indent.iter().copied().chain(strip(line).iter().copied()).collect());
        }
        if leave.starts_with("goto") {
            lines.push(indent.iter().copied().chain(cs(&format!("{done}:;"))).collect());
        }
        let mut text: Text = body[..ms].to_vec();
        for (k, l) in lines.iter().enumerate() {
            if k > 0 {
                text.push('\n');
            }
            text.extend_from_slice(l);
        }
        text.extend_from_slice(sl(body, finish, body.len()));
        texts.push(text);
    }
    Some(texts)
}

pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some((s0, s1)) = find(source, name) else { return Some(vec![]) };
    let (head, body, tail) = (&source[..s0], &source[s0..s1], &source[s1..]);
    if !body.windows(4).any(|w| w == ['g', 'o', 't', 'o']) {
        return Some(vec![]);
    }
    let clean = blank(body);
    let mut results: Vec<(String, Text)> = vec![];
    for m in finditer(&if_re(), &clean, 0, clean.len()) {
        for text in rewrite(body, &clean, &m).unwrap_or_default() {
            let mut full = head.to_vec();
            full.extend(text);
            full.extend_from_slice(tail);
            results.push((FAMILY.to_string(), full));
        }
        if results.len() >= LIMIT {
            break;
        }
    }
    results.truncate(LIMIT);
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_found_walk.variants" => Some(match variants(&text(a[0]), &text(a[1])) {
            None => "ni".to_string(),
            Some(v) => list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])),
        }),
        _ => None,
    }
}
