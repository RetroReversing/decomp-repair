//! common_arm_tail_hoist.py: the statement both arms of an if/else end with, written once after the test (`variants`), and
//! `chain_tail_hoist` for a whole exhaustive if / else-if / else chain. Complete for every argument (no keep-Python domain).
use super::integer_repair_support::{edit, view, View};
use super::pattern_repairs::{close, close_paren, finditer, group, re, rstrip, slice, span, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;

const FAMILY: &str = "common_arm_tail_hoist";
const CHAIN: &str = "chain_tail_hoist";

fn esc(t: &[char]) -> String {
    escape(t).iter().collect()
}

/// Whether `before` ends in a `case` or `default` label, after which a statement starts.
fn after_label(before: &[char]) -> bool {
    re(r"\b(?:case\b[^;{}?:]*|default\s*):$").search(before, 0).is_some()
}

fn rfind_before(t: &[char], ch: char, end: usize) -> isize {
    (0..end.min(t.len())).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

fn squash(t: &[char]) -> Text {
    t.iter().copied().filter(|&c| !py_isspace(c)).collect()
}

/// `_last(block)`.
fn last(block: &[char]) -> Option<(usize, usize)> {
    let stripped = rstrip(block);
    if stripped.last() != Some(&';') {
        return None;
    }
    let n = stripped.len();
    let start = (rfind_before(stripped, ';', n - 1).max(rfind_before(stripped, '{', n)).max(rfind_before(stripped, '}', n)) + 1) as usize;
    let statement = strip(&stripped[start..]);
    if statement.is_empty()
        || re(r"[{}]|\b(?:if|else|for|while|do|switch|case|default|return|break|continue|goto)\b").search(statement, 0).is_some()
    {
        return None;
    }
    let lead = stripped[start..].iter().take_while(|&&c| py_isspace(c)).count();
    Some((start + lead, n))
}

/// `_chain(clean, at)`: (end, [(open, close) of every braced arm]).
fn chain(clean: &[char], mut at: usize) -> Option<(usize, Vec<(usize, usize)>)> {
    let if_re = re(r"\bif\s*\(");
    let then_re = re(r"\s*\{");
    let else_re = re(r"\s*else\b\s*");
    let mut arms = vec![];
    loop {
        let head = if_re.match_at(clean, at);
        let shut = match &head {
            Some(h) => close_paren(clean, h[1].unwrap() - 1),
            None => None,
        };
        let then = match shut {
            Some(s) => then_re.match_at(clean, s),
            None => None,
        };
        let end = match &then {
            Some(t) => close(clean, t[1].unwrap() - 1, '{', '}'),
            None => None,
        };
        let end = end?;
        arms.push((then.unwrap()[1].unwrap(), end - 1));
        let other = else_re.match_at(clean, end)?;
        at = other[1].unwrap();
        if clean.get(at) == Some(&'{') {
            let end = close(clean, at, '{', '}')?;
            arms.push((at + 1, end - 1));
            return Some((end, arms));
        }
    }
}

/// `_leaves(clean, arm)`: the spans of the statements that run last in an arm.
fn leaves(clean: &[char], arm: (usize, usize)) -> Option<Vec<(usize, usize)>> {
    let (start, end) = arm;
    let body = rstrip(slice(clean, start, end));
    if body.last() == Some(&'}') {
        for hit in finditer(&re(r"\bif\s*\("), clean, start, end) {
            let h0 = hit[0].unwrap();
            let before = rstrip(slice(clean, start, h0));
            if let Some(&c) = before.last() {
                if !";{}".contains(c) && !after_label(before) {
                    continue;
                }
            }
            if before.iter().filter(|&&c| c == '{').count() != before.iter().filter(|&&c| c == '}').count() {
                continue;
            }
            if let Some(ch) = chain(clean, h0) {
                if ch.0 == start + body.len() {
                    let mut spans = vec![];
                    for inner in &ch.1 {
                        spans.extend(leaves(clean, *inner)?);
                    }
                    return Some(spans);
                }
            }
        }
        return None;
    }
    let l = last(slice(clean, start, end))?;
    Some(vec![(start + l.0, start + l.1)])
}

fn chain_variants(source: &[char], part: &View) -> Vec<(String, Text)> {
    let clean = &part.clean;
    let mut out = vec![];
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let h0 = hit[0].unwrap();
        let before = rstrip(slice(clean, 0, h0));
        match before.last() {
            Some(c) if ";{}".contains(*c) || after_label(before) => {}
            _ => continue,
        }
        let Some((end, arms)) = chain(clean, h0) else { continue };
        let mut spans: Vec<(usize, usize)> = vec![];
        let mut broke = false;
        for arm in &arms {
            match leaves(clean, *arm) {
                Some(f) => spans.extend(f),
                None => {
                    broke = true;
                    break;
                }
            }
        }
        if broke {
            continue;
        }
        let mut shapes: Vec<Text> = vec![];
        for &(a, b) in &spans {
            let s = squash(slice(clean, a, b));
            if !shapes.contains(&s) {
                shapes.push(s);
            }
        }
        if shapes.len() != 1 {
            continue;
        }
        let (a, b) = spans[0];
        let tail = slice(source, a, b).to_vec();
        let stmt = slice(clean, a, b);
        let mut names: Vec<Text> = vec![];
        for m in re(r"[A-Za-z_]\w*").find_all(stmt) {
            let w = group(stmt, &m, 0).to_vec();
            if !names.contains(&w) {
                names.push(w);
            }
        }
        let region = slice(clean, h0, end);
        if names.iter().any(|n| re(&format!(r"\b[A-Za-z_]\w*[\s*]+{}\s*(?:[;=,\[])", esc(n))).search(region, 0).is_some()) {
            continue;
        }
        let line0 = (rfind_before(source, '\n', h0) + 1) as usize;
        let indent: Text = source[line0.min(source.len())..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut edits: Vec<Edit> = vec![];
        for &(a, b) in &spans {
            let line = (rfind_before(source, '\n', a) + 1) as usize;
            let (mut a, mut b) = (a, b);
            if strip(slice(source, line, a)).is_empty() && source.get(b) == Some(&'\n') {
                a = line;
                b += 1;
            }
            edits.push((a, b, vec![]));
        }
        let mut ins = cs("\n");
        ins.extend_from_slice(&indent);
        ins.extend_from_slice(&tail);
        edits.push((end, end, ins));
        out.push((CHAIN.to_string(), edit(source, &edits)));
    }
    out
}

/// `variants(source, name)`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(String, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let mut out: Vec<(String, Text)> = vec![];
    let then_re = re(r"\s*\{");
    let else_re = re(r"\s*else\s*\{");
    for hit in finditer(&re(r"\bif\s*\("), clean, part.opening + 1, part.end) {
        let (h0, h1) = span(&hit, 0);
        let Some(shut) = close_paren(clean, h1 - 1) else { continue };
        let Some(then) = then_re.match_at(clean, shut) else { continue };
        let t1 = then[1].unwrap();
        let Some(then_end) = close(clean, t1 - 1, '{', '}') else { continue };
        let Some(other) = else_re.match_at(clean, then_end) else { continue };
        let o1 = other[1].unwrap();
        let Some(else_end) = close(clean, o1 - 1, '{', '}') else { continue };
        let then_body = slice(clean, t1, then_end - 1);
        let else_body = slice(clean, o1, else_end - 1);
        let (Some(a), Some(b)) = (last(then_body), last(else_body)) else { continue };
        let tail = &then_body[a.0..a.1];
        if squash(tail) != squash(&else_body[b.0..b.1]) || strip(&then_body[..a.0]).is_empty() {
            continue;
        }
        if !squash(&else_body[..b.0]).is_empty() {
            continue;
        }
        let before = rstrip(slice(clean, 0, h0));
        let ok_end = matches!(before.last(), Some(c) if ";{}".contains(*c)) || after_label(before);
        let else_end_word = {
            let n = before.len();
            n >= 4 && &before[n - 4..] == &['e', 'l', 's', 'e'][..] && (n == 4 || !(before[n - 5].is_alphanumeric() || before[n - 5] == '_'))
        };
        if !ok_end && !else_end_word {
            continue;
        }
        let line0 = (rfind_before(source, '\n', h0) + 1) as usize;
        let indent: Text = source[line0.min(source.len())..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let kept = rstrip(slice(source, t1, t1 + a.0));
        let mut text: Text = slice(source, h0, t1).to_vec();
        text.extend_from_slice(kept);
        text.push('\n');
        text.extend_from_slice(&indent);
        text.extend(cs("}\n"));
        text.extend_from_slice(&indent);
        text.extend_from_slice(strip(slice(source, t1 + a.0, t1 + a.1)));
        if before.ends_with(&['e', 'l', 's', 'e']) {
            let mut wrapped = cs("{\n");
            wrapped.extend_from_slice(&indent);
            wrapped.extend_from_slice(&text);
            wrapped.push('\n');
            wrapped.extend_from_slice(&indent);
            wrapped.push('}');
            text = wrapped;
        }
        let edits: Vec<Edit> = vec![(h0, else_end, text)];
        out.push((FAMILY.to_string(), edit(source, &edits)));
    }
    let made: Vec<Text> = out.iter().map(|(_, t)| t.clone()).collect();
    for child in chain_variants(source, &part) {
        if !made.contains(&child.1) {
            out.push(child);
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "common_arm_tail_hoist.variants" => {
            let r = variants(&text(a[0]), &text(a[1]));
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_if_right_after_a_case_label_is_hoisted() {
        let source = cs("void f(int k) {\n    switch (k) {\n    case 7:\n        if (k) {\n            a();\n            g++;\n        } else {\n            g++;\n        }\n        break;\n    }\n}\n");
        assert!(!variants(&source, &cs("f")).is_empty());
    }
}
