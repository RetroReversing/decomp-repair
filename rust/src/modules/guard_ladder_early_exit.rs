//! guard_ladder_early_exit.py: a ladder of nested guards that all fail to one labelled tail, written as the early exit those
//! guards were (and the prefix variant). Complete except for an impossible internal state (`ni`).
use super::cs;
use super::csource::{blank, find, strip};
use super::goto_tail_early_exit::{lines, loose, DECLARES, LAST_RETURN};
use super::pattern_repairs::{close, close_paren, finditer, group, negate, re, re_m, rstrip, slice, slice_from};
use crate::pyre::Regex;
use std::collections::BTreeSet;

type Text = Vec<char>;
type Caps = Vec<Option<usize>>;

const FAMILY: &str = "guard_ladder_early_exit";
const PREFIX_FAMILY: &str = "guard_ladder_prefix_exit";
const LABELS: &str = r"(?:\s*;)*(?:\s*(?!(?:default|case)\b)[A-Za-z_]\w*\s*:(?!:)(?:\s*;)*)+";

fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn count(t: &[char], c: char) -> usize {
    t.iter().filter(|&&d| d == c).count()
}
fn balanced(t: &[char]) -> bool {
    count(t, '{') == count(t, '}')
}
/// `pattern.match(clean, pos, endpos)`.
fn match_to(p: &Regex, clean: &[char], pos: usize, end: usize) -> Option<Caps> {
    if pos > end {
        return None;
    }
    p.match_at(&clean[..end.min(clean.len())], pos)
}
fn strip_chars<'a>(t: &'a [char], set: &str) -> &'a [char] {
    let (mut a, mut b) = (0, t.len());
    while a < b && set.contains(t[a]) {
        a += 1;
    }
    while b > a && set.contains(t[b - 1]) {
        b -= 1;
    }
    &t[a..b]
}
/// `re.search(r'\b(?:case|default)\b|(?m:^\s*[A-Za-z_]\w*\s*:)', text)` (the inline-flag group split in two).
fn has_label_or_case(text: &[char], with_goto: bool) -> bool {
    let words = if with_goto { r"\b(?:case|default|goto)\b" } else { r"\b(?:case|default)\b" };
    re(words).search(text, 0).is_some() || re_m(r"^\s*[A-Za-z_]\w*\s*:").search(text, 0).is_some()
}
fn declares(row: &[char]) -> bool {
    re(DECLARES).match_at(row, 0).is_some()
}

/// `_split(condition, operator)`.
fn split(condition: &[char], operator: &str) -> Vec<Text> {
    let (mut depth, mut last, mut parts) = (0i64, 0usize, vec![]);
    for m in re(r"[(\[]|[)\]]|&&|\|\|").find_all(condition) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let token = st(&condition[a..b]);
        if token == "(" || token == "[" {
            depth += 1;
        } else if token == ")" || token == "]" {
            depth -= 1;
        } else if depth == 0 && token == operator {
            parts.push(condition[last..a].to_vec());
            last = b;
        }
    }
    parts.push(condition[last..].to_vec());
    parts.iter().map(|p| strip(p).to_vec()).collect()
}

/// `_unwrap(condition)`.
fn unwrap(condition: &[char]) -> Text {
    let mut c = condition.to_vec();
    while c.first() == Some(&'(') && close_paren(&c, 0) == Some(c.len()) {
        c = strip(&c[1..c.len() - 1]).to_vec();
    }
    c
}

fn bang(inner: &[char]) -> Text {
    let mut t = cs("!(");
    t.extend_from_slice(inner);
    t.push(')');
    t
}

/// `_failures(condition)`.
fn failures(condition: &[char]) -> Vec<Text> {
    let condition = unwrap(condition);
    if split(&condition, "||").len() > 1 {
        return vec![bang(&condition)];
    }
    let mut result = vec![];
    let neg_name = re(r"![\w.>\[\]-]+\Z");
    let plain = re(r"[A-Za-z_][\w.>\[\]-]*\Z");
    for part in split(&condition, "&&") {
        let part = unwrap(&part);
        if split(&part, "||").len() > 1 || split(&part, "&&").len() > 1 {
            result.push(bang(&part));
            continue;
        }
        if let Some(inverse) = negate(&part).filter(|i| !i.is_empty()) {
            result.push(inverse);
            continue;
        }
        if part.first() == Some(&'!') {
            let rest = strip(&part[1..]).to_vec();
            if rest.first() == Some(&'(') && close_paren(&rest, 0) == Some(rest.len()) {
                result.push(strip(&rest[1..rest.len() - 1]).to_vec());
                continue;
            }
        }
        if neg_name.match_at(&part, 0).is_some() {
            result.push(part[1..].to_vec());
        } else if plain.match_at(&part, 0).is_some() {
            let mut t = vec!['!'];
            t.extend_from_slice(&part);
            result.push(t);
        } else {
            result.push(bang(&part));
        }
    }
    result
}

/// `_if(source, clean, at, end)`: `(condition, body start, body end, stop)`.
fn if_at(source: &[char], clean: &[char], at: usize, end: usize) -> Option<(Text, usize, usize, usize)> {
    let m = match_to(&re(r"\s*if\s*\("), clean, at, end)?;
    let cond_close = close_paren(clean, m[1].unwrap() - 1).filter(|&c| c != 0)?;
    let brace = match_to(&re(r"\s*\{"), clean, cond_close, end)?;
    let block_end = close(clean, brace[1].unwrap() - 1, '{', '}').filter(|&c| c != 0)?;
    if block_end > end || match_to(&re(r"\s*else\b"), clean, block_end, end).is_some() {
        return None;
    }
    Some((strip(slice(source, m[1].unwrap(), cond_close - 1)).to_vec(), brace[1].unwrap(), block_end - 1, block_end))
}

type Level = (Vec<Text>, usize, usize, usize, usize);

/// `_level(source, clean, start, end, labels)`.
fn level(source: &[char], clean: &[char], start: usize, end: usize, labels: &BTreeSet<Text>) -> Option<Level> {
    let (mut tests, mut jumps, mut at) = (vec![], 0usize, start);
    let head = re(r"\s*if\s*\(");
    let jump_re = re(r"\s*(?:\{\s*goto\s+(\w+)\s*;\s*\}|goto\s+(\w+)\s*;)");
    let else_re = re(r"\s*else\b");
    while let Some(m) = match_to(&head, clean, at, end) {
        let Some(cond_close) = close_paren(clean, m[1].unwrap() - 1).filter(|&c| c != 0) else { break };
        let Some(jump) = match_to(&jump_re, clean, cond_close, end) else { break };
        let name: Text = if jump[2].is_some() { group(clean, &jump, 1).to_vec() } else { group(clean, &jump, 2).to_vec() };
        if !labels.contains(&name) || match_to(&else_re, clean, jump[1].unwrap(), end).is_some() {
            break;
        }
        tests.push(strip(slice(source, m[1].unwrap(), cond_close - 1)).to_vec());
        jumps += 1;
        at = jump[1].unwrap();
    }
    if let Some((condition, inner_start, inner_end, stop)) = if_at(source, clean, at, end) {
        if let Some(after) = match_to(&re(r"\s*goto\s+(\w+)\s*;"), clean, stop, end) {
            if labels.contains(group(clean, &after, 1)) && strip(slice(clean, after[1].unwrap(), end)).is_empty() {
                if let Some(inner) = level(source, clean, inner_start, inner_end, labels) {
                    let mut t = tests.clone();
                    t.extend(failures(&condition));
                    t.extend(inner.0);
                    return Some((t, jumps + 1 + inner.1, inner.2, inner.3, inner.4 + 1));
                }
            }
        }
    }
    let work = slice(clean, at, end);
    let last = re(LAST_RETURN).search(work, 0)?;
    let rs = last[2].unwrap();
    if !balanced(&work[..rs]) {
        return None;
    }
    Some((tests, jumps, at, end, 0))
}

fn if_re() -> Regex {
    re(r"(?<![\w.>])if\s*\(")
}

/// `_later_ladder(source, clean, start, end, labels)`.
fn later_ladder(source: &[char], clean: &[char], start: usize, end: usize, labels: &BTreeSet<Text>) -> Option<(usize, Level)> {
    for statement in finditer(&if_re(), clean, start, end) {
        let at = statement[0].unwrap();
        let before = slice(clean, start, at);
        if !balanced(before)
            || strip_chars(before, " \t\n;").is_empty()
            || re(r"[;{}]\s*\Z").search(before, 0).is_none()
            || re(r"\belse\s*\Z").search(before, 0).is_some()
        {
            continue;
        }
        let Some(lv) = level(source, clean, at, end, labels) else { continue };
        if lv.4 == 0 {
            continue;
        }
        if before.split(|&c| c == '\n').any(declares)
            || has_label_or_case(before, false)
            || labels.iter().any(|l| re(&format!(r"\bgoto\s+{}\b", st(l))).search(before, 0).is_some())
        {
            continue;
        }
        return Some((at, lv));
    }
    None
}

/// `_joined(tests)`.
fn joined(tests: &[Text]) -> Text {
    let cast = re(r"\(\s*[A-Za-z_]\w*(?:\s*\*+)?\s*\)\Z");
    let mut out = vec![];
    for (i, part) in tests.iter().enumerate() {
        if i > 0 {
            out.extend(cs(" || "));
        }
        if loose(part) && cast.match_at(part, 0).is_none() {
            out.push('(');
            out.extend_from_slice(part);
            out.push(')');
        } else {
            out.extend_from_slice(part);
        }
    }
    out
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `variants(source, name)`; `None`: a state the Python would raise on.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let lim = span.1.min(clean.len());
    let Some(opening) = (span.0..lim).find(|&i| clean[i] == '{') else { return Some(vec![]) };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return Some(vec![]) };
    let body_end = end - 1;
    let void = re(&format!(r"\bvoid\s+{}\s*\(", st(&super::escape(name)))).search(slice(&clean, 0, opening), 0).is_some();
    let labels_re = re(LABELS);
    let label_name = re(r"([A-Za-z_]\w*)\s*:");
    for statement in finditer(&if_re(), &clean, opening + 1, body_end) {
        let sstart = statement[0].unwrap();
        let before = slice(&clean, opening + 1, sstart);
        if !balanced(before) || re(r"(?:\A|[;{}])\s*\Z").search(before, 0).is_none() {
            continue;
        }
        let Some((condition, block_start, block_end, stop)) = if_at(source, &clean, sstart, body_end) else { continue };
        let Some(labelled) = match_to(&labels_re, &clean, stop, body_end) else { continue };
        let lab_text = slice(&clean, stop, labelled[1].unwrap());
        let names: Vec<Text> = label_name.find_all(lab_text).iter().map(|m| group(lab_text, m, 1).to_vec()).collect();
        let labels: BTreeSet<Text> = names.iter().cloned().collect();
        let mut ladder_start: Option<usize> = None;
        let mut lv = level(source, &clean, block_start, block_end, &labels);
        if lv.as_ref().map_or(true, |l| l.4 == 0) {
            let Some((ls, l)) = later_ladder(source, &clean, block_start, block_end, &labels) else { continue };
            ladder_start = Some(ls);
            lv = Some(l);
        }
        let (tests, jumps, work_start, work_end, _) = lv.unwrap();
        let inner = slice(&clean, opening, end);
        let total: usize = labels.iter().map(|l| re(&format!(r"\bgoto\s+{}\b", st(l))).find_all(inner).len()).sum();
        if jumps != total {
            continue;
        }
        let lab_end = labelled[1].unwrap();
        let mut tail = slice(source, lab_end, body_end).to_vec();
        let tail_clean = slice(&clean, lab_end, body_end);
        if strip_chars(tail_clean, " \t\n;").is_empty() || has_label_or_case(tail_clean, true) {
            continue;
        }
        let ends = re(LAST_RETURN).search(tail_clean, 0);
        if ends.as_ref().map_or(true, |e| !balanced(&tail_clean[..e[2].unwrap()])) {
            if !void {
                continue;
            }
            let margin = re_m(r"^([ \t]*)\S").search(&tail, 0);
            let mut t = rstrip(&tail).to_vec();
            t.push('\n');
            match margin {
                Some(m) => t.extend_from_slice(group(&tail, &m, 1)),
                None => t.extend(cs("    ")),
            }
            t.extend(cs("return;"));
            tail = t;
        }
        let line = source[..sstart.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let indent = slice(source, line, sstart).to_vec();
        if !strip(&indent).is_empty() {
            continue;
        }
        let mut work = slice(source, work_start, work_end).to_vec();
        let work_clean = slice(&clean, work_start, work_end);
        if void {
            let last = re(LAST_RETURN).search(work_clean, 0)?;
            if strip(group(work_clean, &last, 2)).is_empty() {
                work.truncate(last[2].unwrap());
            }
        }
        let mut deeper = indent.clone();
        deeper.extend(cs("    "));
        let mut moved: Text = if !strip(&work).is_empty() { lines(&work, &indent) } else { vec![] };
        if work_clean.split(|&c| c == '\n').any(declares) {
            moved = cat(&[&indent, &cs("{\n"), &lines(&work, &deeper), &indent, &cs("}\n")]);
        }
        let closing_at = source[..body_end.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
        let head = &source[..line.min(source.len())];
        let rest = slice_from(source, closing_at);
        if let Some(ls) = ladder_start {
            let fails = joined(&failures(&condition));
            let jump = cat(&[&indent, &cs("if ("), &fails, &cs(") {\n"), &indent, &cs("    goto "), &names[0], &cs(";\n"), &indent, &cs("}\n")]);
            let prefix = lines(rstrip(slice(source, block_start, ls)), &indent);
            let mut anchors: Text = vec![];
            for n in &names {
                anchors.extend_from_slice(n);
                anchors.extend(cs(":\n"));
            }
            let exits = cat(&[&indent, &cs("if ("), &joined(&tests), &cs(") {\n"), &anchors, &lines(&tail, &deeper), &indent, &cs("}\n")]);
            return Some(vec![(PREFIX_FAMILY.to_string(), cat(&[head, &jump, &prefix, &exits, &moved, rest]))]);
        }
        let mut either = failures(&condition);
        either.extend(tests.iter().cloned());
        let mut result = vec![];
        for texts in [vec![joined(&either)], either.clone()] {
            let mut exits: Text = vec![];
            for text in &texts {
                exits.extend(cat(&[&indent, &cs("if ("), text, &cs(") {\n"), &lines(&tail, &deeper), &indent, &cs("}\n")]));
            }
            result.push((FAMILY.to_string(), cat(&[head, &exits, &moved, rest])));
        }
        return Some(result);
    }
    Some(vec![])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_ladder_early_exit.variants" => {
            let r = variants(&text(a[0]), &text(a[1]))?;
            Some(list(&r, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => None,
    }
}
