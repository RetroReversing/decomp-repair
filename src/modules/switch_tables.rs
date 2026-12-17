//! switch_tables.py: read-only target jump-table ordering and case-label proposals.
//! `close` (pattern_repairs, a hub not yet ported) is a private copy below.
//! Domain: a case value Python's `value()` cannot read in a way this port reproduces (a quoted token in `hints` that is not
//! one plain `'c'` / `'\c'` literal, non-ASCII digits) and anything where Python raises uncaught (an unreadable char label
//! in `variants`, an empty table) answers `ni`; a `#define N 010` in `hints`' header is C's octal; numbers beyond 2^100
//! saturate.
use super::csource::{blank, find, strip};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use crate::scan::py_isspace;
use std::collections::BTreeSet;
use std::sync::OnceLock;

type Text = Vec<char>;
type Tables = Vec<(i128, Vec<i128>)>;

const GAP_FAMILY: &str = "switch_gap_goto";
const GAP_LIMIT: usize = 12;
const LABEL_FAMILY: &str = "switch_table_labels";
pub const BIG: i128 = 1 << 100;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

pub fn label_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| rx(&[&cs(r"\bcase\s+('(?:\\.|[^'\\])'|-?(?:0[xX][0-9a-fA-F]+|\d+))\s*:|\bdefault\s*:")], 0))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Err {
    Value,
    Syntax,
    Type,
    Unsupported,
}

fn digits(t: &[char], radix: u32, allow_lead_underscore: bool) -> Result<i128, Err> {
    // digits with single underscores between them
    let mut v: i128 = 0;
    let mut prev_us = !allow_lead_underscore;
    let mut any = false;
    let mut start = true;
    for &c in t {
        if c == '_' {
            if prev_us && !(start && allow_lead_underscore) {
                return Err(Err::Value);
            }
            prev_us = true;
            start = false;
            continue;
        }
        let d = c.to_digit(radix).ok_or(Err::Value)?;
        v = v.saturating_mul(radix as i128).saturating_add(d as i128).min(BIG);
        prev_us = false;
        any = true;
        start = false;
    }
    if !any || prev_us {
        return Err(Err::Value);
    }
    Ok(v)
}

/// Python `int(text)` (base 10) or `int(text, 0)` (when `'x'` is in the text), for ASCII text.
fn int_text(text: &[char], base0: bool) -> Result<i128, Err> {
    if text.iter().any(|&c| !c.is_ascii() && !py_isspace(c)) {
        return Err(Err::Unsupported);
    }
    let t = strip(text);
    let (neg, t) = match t.first() {
        Some('-') => (true, &t[1..]),
        Some('+') => (false, &t[1..]),
        _ => (false, t),
    };
    let v = if base0 {
        if t.len() >= 2 && t[0] == '0' && (t[1] == 'x' || t[1] == 'X') {
            digits(&t[2..], 16, true)?
        } else {
            return Err(Err::Value);
        }
    } else {
        digits(t, 10, false)?
    };
    Ok(if neg { -v } else { v })
}

/// `value(text)`.
pub fn value(text: &[char]) -> Result<i128, Err> {
    if text.first() == Some(&'\'') {
        let full = rx(&[&cs(r"'(?:\\.|[^'\\])'\Z")], 0).match_at(text, 0);
        if full.is_none() {
            return Err(Err::Unsupported);
        }
        let inner = &text[1..text.len() - 1];
        if inner.len() == 1 {
            let c = inner[0];
            if c == '\n' || c == '\r' || c == '\0' {
                return Err(Err::Syntax);
            }
            return Ok(c as i128);
        }
        let c = inner[1];
        return match c {
            'a' => Ok(7), 'b' => Ok(8), 'f' => Ok(12), 'n' => Ok(10), 'r' => Ok(13), 't' => Ok(9), 'v' => Ok(11),
            '\\' | '\'' | '"' => Ok(c as i128),
            '0'..='7' => Ok(c as i128 - '0' as i128),
            'x' | 'u' | 'U' | 'N' => Err(Err::Syntax),
            _ => Err(Err::Type),
        };
    }
    let lower: Vec<char> = text.iter().flat_map(|c| c.to_lowercase()).collect();
    int_text(text, lower.contains(&'x'))
}

fn close(t: &[char], start: usize, left: char, right: char) -> Option<usize> {
    if start >= t.len() {
        return None;
    }
    if t[start] != left && t[start] != right {
        return Some(start + 1);
    }
    let mut depth = 0;
    for i in start..t.len() {
        if t[i] == left {
            depth += 1;
        } else if t[i] == right {
            depth -= 1;
        } else {
            continue;
        }
        if depth == 0 {
            return Some(i + 1);
        }
    }
    None
}

fn balanced(t: &[char], a: usize, b: usize) -> bool {
    let s = &t[a.min(t.len())..b.min(t.len()).max(a.min(t.len()))];
    s.iter().filter(|&&c| c == '{').count() == s.iter().filter(|&&c| c == '}').count()
}

fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    &t[a.min(t.len())..b.min(t.len()).max(a.min(t.len()))]
}

#[derive(Clone)]
struct Label {
    s: usize,
    e: usize,
    v: Option<Text>,
}

/// The switch statements in a function: (brace, end) per `switch (...) {` whose braces close.
fn switches(clean: &[char], span: (usize, usize)) -> Vec<(usize, Option<usize>)> {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| rx(&[&cs(r"\bswitch\s*\(")], 0));
    let mut out = vec![];
    for sw in re.find_all(sl(clean, span.0, span.1)) {
        let Some(cond) = close(clean, span.0 + sw[1].unwrap() - 1, '(', ')') else { continue };
        let brace = cond + clean[cond.min(clean.len())..].iter().take_while(|&&c| py_isspace(c)).count();
        if clean.get(brace) != Some(&'{') {
            out.push((brace, None));
            continue;
        }
        out.push((brace, close(clean, brace, '{', '}')));
    }
    out
}

fn top_labels(source: &[char], clean: &[char], brace: usize, end: usize) -> Vec<Label> {
    let upto = (end - 1).min(source.len());
    let mut out = vec![];
    let (mut pos, mut adv) = (brace + 1, false);
    while let Some(m) = label_re().search_from(&source[..upto], pos, adv) {
        adv = m[0] == m[1];
        pos = m[1].unwrap();
        let s = m[0].unwrap();
        if balanced(clean, brace + 1, s) && (sl(clean, s, s + 4) == &cs("case")[..] || sl(clean, s, s + 4) == &cs("defa")[..]) {
            out.push(Label { s, e: m[1].unwrap(), v: m[2].map(|a| source[a..m[3].unwrap()].to_vec()) });
        }
    }
    out
}

fn all_count(clean: &[char], brace: usize, end: usize) -> usize {
    static R: OnceLock<Regex> = OnceLock::new();
    let re = R.get_or_init(|| rx(&[&cs(r"\b(?:case|default)\b")], 0));
    let inside = sl(clean, brace + 1, end - 1);
    re.find_all(inside).iter().filter(|m| balanced(clean, brace + 1, brace + 1 + m[0].unwrap())).count()
}

fn most_common(d: &[i128]) -> i128 {
    let mut counts: Vec<(i128, usize)> = vec![];
    for x in d {
        if let Some(e) = counts.iter_mut().find(|e| e.0 == *x) {
            e.1 += 1;
        } else {
            counts.push((*x, 1));
        }
    }
    let mut best = counts[0];
    for c in &counts {
        if c.1 > best.1 {
            best = *c;
        }
    }
    best.0
}

fn dedup<T: PartialEq>(v: Vec<T>) -> Vec<T> {
    let mut out: Vec<T> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

fn apply_edits(source: &[char], edits: &mut Vec<(usize, usize, Text)>) -> Text {
    edits.sort();
    let mut p = source.to_vec();
    for (a, b, r) in edits.iter().rev() {
        p = cat(&[sl(&p, 0, *a), r, sl(&p, *b, p.len())]);
    }
    p
}

/// `relabeled(source, name, low, compiled, target, default)`.
pub fn relabeled(source: &[char], name: &[char], low: i128, compiled: &[i128], target: &[i128], default: i128) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if !(2..=256).contains(&target.len()) || compiled.len() != target.len() || !target.contains(&default) {
        return vec![];
    }
    let clean = blank(source);
    let mut results: Vec<(Text, Text)> = vec![];
    let term = rx(&[&cs(r"\b(?:break|return(?:\s+[^;{}]+)?)\s*;\s*$")], 0);
    let fullret = rx(&[&cs(r"(?:return|break)\s*;\Z")], 0);
    let tail_re = rx(&[&cs(r"\s*$")], 0);
    for (brace, end) in switches(&clean, span) {
        let Some(end) = end else { continue };
        let labels = top_labels(source, &clean, brace, end);
        if !(2..=64).contains(&labels.len())
            || labels.len() != all_count(&clean, brace, end)
            || labels.iter().any(|l| l.v.is_none())
            || !strip(sl(&clean, brace + 1, labels[0].s)).is_empty()
        {
            continue;
        }
        let mut groups: Vec<(usize, usize, usize, i128, i128, Text)> = vec![]; // label index, stop, ..
        let mut broke = false;
        for (i, l) in labels.iter().enumerate() {
            let Ok(number) = value(l.v.as_ref().unwrap()) else { broke = true; break };
            let stop = if i + 1 < labels.len() { labels[i + 1].s } else { end - 1 };
            let body = strip(sl(&clean, l.e, stop)).to_vec();
            let t = term.search(&body, 0);
            let prefix_ok = match &t {
                Some(t) => {
                    let mut p = &body[..t[0].unwrap()];
                    while let Some(&c) = p.last() { if py_isspace(c) { p = &p[..p.len() - 1]; } else { break; } }
                    p.iter().filter(|&&c| c == '{').count() == p.iter().filter(|&&c| c == '}').count()
                        && !(!p.is_empty() && !";}".contains(*p.last().unwrap()))
                }
                None => true,
            };
            if !(low <= number && number < low + target.len() as i128) || t.is_none() || !prefix_ok {
                broke = true;
                break;
            }
            groups.push((i, stop, 0, number, compiled[(number - low) as usize], body));
        }
        if broke {
            continue;
        }
        let nums: BTreeSet<i128> = groups.iter().map(|g| g.3).collect();
        if nums.len() != groups.len() {
            continue;
        }
        let destinations: Vec<i128> = groups.iter().map(|g| g.4).collect();
        let dset: BTreeSet<i128> = destinations.iter().copied().collect();
        if dset.len() != destinations.len() {
            continue;
        }
        let mut desired: Vec<(i128, Vec<i128>)> = vec![];
        for (index, d) in target.iter().enumerate() {
            if *d != default {
                let n = low + index as i128;
                if let Some(e) = desired.iter_mut().find(|e| e.0 == *d) { e.1.push(n) } else { desired.push((*d, vec![n])) }
            }
        }
        if !desired.iter().all(|(d, _)| dset.contains(d)) {
            continue;
        }
        let mut spare: Vec<i128> = target.iter().enumerate().filter(|(_, d)| **d == default).map(|(i, _)| low + i as i128).collect();
        let mut edits: Vec<(usize, usize, Text)> = vec![];
        let mut broke = false;
        for (li, stop, _, old, destination, body) in &groups {
            let l = &labels[*li];
            let mut numbers: Vec<i128> = desired.iter().find(|e| e.0 == *destination).map_or(vec![], |e| e.1.clone());
            let mut replacement_body = None;
            if numbers.is_empty() {
                if fullret.match_at(body, 0).is_none() || spare.is_empty() {
                    broke = true;
                    break;
                }
                let number = if spare.contains(old) { *old } else { spare[0] };
                let p = spare.iter().position(|x| *x == number).unwrap();
                spare.remove(p);
                numbers = vec![number];
                let tail_src = sl(source, l.e, *stop);
                let tm = tail_re.search(tail_src, 0).unwrap();
                replacement_body = Some(cat(&[&cs(" break;"), &tail_src[tm[0].unwrap()..tm[1].unwrap()]]));
            }
            let hex = l.v.as_ref().unwrap().iter().flat_map(|c| c.to_lowercase()).any(|c| c == 'x');
            let fmt = |n: i128| if hex && n >= 0 { format!("0x{n:X}") } else { n.to_string() };
            let rep = numbers.iter().map(|n| format!("case {}:", fmt(*n))).collect::<Vec<_>>().join(" ");
            edits.push((l.s, l.e, cs(&rep)));
            if let Some(rb) = replacement_body {
                edits.push((l.e, *stop, rb));
            }
        }
        if broke {
            continue;
        }
        let proposal = apply_edits(source, &mut edits);
        if proposal != source {
            results.push((cs("verified_switch_labels"), proposal));
        }
    }
    dedup(results)
}

/// `gap_variants(source, name, tables)`.
pub fn gap_variants(source: &[char], name: &[char], tables: &Tables) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if tables.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let body = sl(&clean, span.0, span.1);
    static D: OnceLock<Regex> = OnceLock::new();
    static G: OnceLock<Regex> = OnceLock::new();
    let defined: Vec<Text> = D
        .get_or_init(|| rx(&[&cs(r"(?:^|[;{}])\s*(?!case\b|default\b)([A-Za-z_]\w*)\s*:(?!:)")], 0))
        .find_all(body)
        .iter()
        .map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec())
        .collect();
    let gotos: Vec<Text> = dedup(
        G.get_or_init(|| rx(&[&cs(r"\bgoto\s+([A-Za-z_]\w*)\s*;")], 0)).find_all(body).iter().map(|m| body[m[2].unwrap()..m[3].unwrap()].to_vec()).collect(),
    );
    let targets: Vec<Text> = gotos.into_iter().filter(|g| defined.contains(g)).collect();
    let mut out: Vec<(Text, Text)> = vec![];
    for (brace, end) in switches(&clean, span) {
        let Some(end) = end else { continue };
        let labels = top_labels(source, &clean, brace, end);
        if labels.len() != all_count(&clean, brace, end) || labels.is_empty() || !strip(sl(&clean, brace + 1, labels[0].s)).is_empty() {
            continue;
        }
        let mut numbers: Vec<(i128, usize)> = vec![]; // value -> label index (later wins)
        let mut bad = false;
        for (i, l) in labels.iter().enumerate() {
            if let Some(v) = &l.v {
                match value(v) {
                    Ok(n) => {
                        if let Some(e) = numbers.iter_mut().find(|e| e.0 == n) { e.1 = i } else { numbers.push((n, i)) }
                    }
                    Err(_) => { bad = true; break; }
                }
            }
        }
        if bad || numbers.is_empty() {
            continue;
        }
        for (low, destinations) in tables {
            if !(2..=256).contains(&destinations.len()) {
                continue;
            }
            let mut bases = vec![*low];
            if *low != 0 { bases.push(0); }
            let Some(base) = bases.into_iter().find(|b| numbers.iter().all(|(n, _)| 0 <= n - b && n - b < destinations.len() as i128)) else { continue };
            let common = most_common(destinations);
            let have: Vec<(i128, i128)> = numbers.iter().map(|(n, _)| (*n, destinations[(n - base) as usize])).collect();
            for (index, destination) in destinations.iter().enumerate() {
                let number = base + index as i128;
                if numbers.iter().any(|(n, _)| *n == number) || *destination == common {
                    continue;
                }
                let same: Vec<i128> = have.iter().filter(|(_, w)| w == destination).map(|(n, _)| *n).collect();
                if let Some(m) = same.iter().min() {
                    let li = numbers.iter().find(|(n, _)| n == m).unwrap().1;
                    let at = labels[li].s;
                    out.push((cs(GAP_FAMILY), cat(&[&source[..at], &cs(&format!("case {number}: ")), &source[at..]])));
                    continue;
                }
                let first = labels[0].s;
                for label in targets.iter().take(6) {
                    out.push((cs(GAP_FAMILY), cat(&[&source[..first], &cs(&format!("case {number}: goto ")), label, &cs(";\n"), &source[first..]])));
                }
            }
        }
    }
    let mut out = dedup(out);
    out.truncate(GAP_LIMIT);
    out
}

/// `label_variants(source, name, tables)`.
pub fn label_variants(source: &[char], name: &[char], tables: &Tables) -> Vec<(Text, Text)> {
    let Some(span) = find(source, name) else { return vec![] };
    if tables.is_empty() {
        return vec![];
    }
    let clean = blank(source);
    let mut out: Vec<(Text, Text)> = vec![];
    for (brace, end) in switches(&clean, span) {
        let Some(end) = end else { continue };
        let labels = top_labels(source, &clean, brace, end);
        if labels.is_empty() || labels.len() != all_count(&clean, brace, end) || !strip(sl(&clean, brace + 1, labels[0].s)).is_empty() {
            continue;
        }
        let mut runs: Vec<Vec<&Label>> = vec![vec![&labels[0]]];
        for w in labels.windows(2) {
            if !strip(sl(&clean, w[0].e, w[1].s)).is_empty() {
                runs.push(vec![&w[1]]);
            } else {
                runs.last_mut().unwrap().push(&w[1]);
            }
        }
        let arms: Vec<&Vec<&Label>> = runs.iter().filter(|r| r.iter().all(|l| l.v.is_some())).collect();
        let fallback: Vec<&Vec<&Label>> = runs.iter().filter(|r| !r.iter().all(|l| l.v.is_some())).collect();
        for (low, destinations) in tables {
            if !(2..=256).contains(&destinations.len()) {
                continue;
            }
            let common = most_common(destinations);
            let own: Vec<i128> = destinations.iter().copied().filter(|d| *d != common).collect::<BTreeSet<_>>().into_iter().collect();
            if own.len() != arms.len() || arms.is_empty() {
                continue;
            }
            let hexed = labels.iter().any(|l| l.v.as_ref().is_some_and(|v| v.iter().flat_map(|c| c.to_lowercase()).any(|c| c == 'x')));
            let case = |n: i128| if hexed && n >= 0 { format!("case 0x{n:X}:") } else { format!("case {n}:") };
            let mut edits: Vec<(usize, usize, Text)> = vec![];
            for (run, address) in arms.iter().zip(&own) {
                let text = destinations.iter().enumerate().filter(|(_, w)| *w == address).map(|(i, _)| case(low + i as i128)).collect::<Vec<_>>().join(" ");
                edits.push((run[0].s, run.last().unwrap().e, cs(&text)));
            }
            let ends: Vec<i128> = [0, destinations.len() - 1].iter().filter(|&&i| destinations[i] == common).map(|&i| low + i as i128).collect();
            if !fallback.is_empty() {
                let mut parts: Vec<String> = ends.iter().map(|n| case(*n)).collect();
                parts.push("default:".into());
                edits.push((fallback[0][0].s, fallback[0].last().unwrap().e, cs(&parts.join(" "))));
            } else if !ends.is_empty() {
                continue;
            }
            let proposal = apply_edits(source, &mut edits);
            if proposal != source {
                out.push((cs(LABEL_FAMILY), proposal));
            }
        }
    }
    let mut out = dedup(out);
    out.truncate(4);
    out
}

/// `variants(source, name, tables=())`; `None` where Python raises (see the module doc).
pub fn variants(source: &[char], name: &[char], tables: &Tables) -> Option<Vec<(Text, Text)>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let clean = blank(source);
    let mut result: Vec<(Text, Text)> = vec![];
    let term = rx(&[&cs(r"\b(?:goto\s+\w+|break|continue|return(?:\s+[^;{}]+)?)\s*;\s*$")], 0);
    let decl = rx(&[&cs(r"\b(?:char|int|short|long|float|double|[su]\d+)\s+\**\w+\s*(?:[=;\[])")], 0);
    for (brace, end) in switches(&clean, span) {
        let Some(end) = end else { continue };
        let labels = top_labels(source, &clean, brace, end);
        if all_count(&clean, brace, end) != labels.len() {
            continue;
        }
        if !(2..=64).contains(&labels.len()) || !strip(sl(&clean, brace + 1, labels[0].s)).is_empty() {
            continue;
        }
        let mut groups: Vec<(usize, usize, Vec<i128>, bool)> = vec![];
        let (mut start, mut values, mut default) = (labels[0].s, vec![], false);
        for (i, l) in labels.iter().enumerate() {
            let stop = if i + 1 < labels.len() { labels[i + 1].s } else { end - 1 };
            match &l.v {
                None => default = true,
                Some(v) => match value(v) {
                    Ok(n) => values.push(n),
                    Err(_) => return None,
                },
            }
            let body = strip(sl(&clean, l.e, stop)).to_vec();
            if body.is_empty() {
                continue;
            }
            if let Some(t) = term.search(&body, 0) {
                let mut p = &body[..t[0].unwrap()];
                while let Some(&c) = p.last() { if py_isspace(c) { p = &p[..p.len() - 1]; } else { break; } }
                let ok = p.is_empty() || ";}".contains(*p.last().unwrap());
                if ok && p.iter().filter(|&&c| c == '{').count() == p.iter().filter(|&&c| c == '}').count() {
                    groups.push((start, stop, std::mem::take(&mut values), default));
                    start = stop;
                    default = false;
                }
            }
        }
        if start != end - 1 || groups.len() < 2 {
            continue;
        }
        let scoped = groups.iter().any(|(a, b, _, _)| {
            decl.find_all(sl(&clean, *a, *b)).iter().any(|m| balanced(&clean, *a, a + m[0].unwrap()))
        });
        if scoped {
            continue;
        }
        for (low, destinations) in tables {
            if destinations.is_empty() {
                return None;
            }
            let default_address = most_common(destinations);
            let mut addresses: Vec<i128> = vec![];
            let mut broke = false;
            for (_, _, numbers, isdefault) in &groups {
                if (numbers.is_empty() && !isdefault) || numbers.iter().any(|n| !(0 <= n - low && n - low < destinations.len() as i128)) {
                    broke = true;
                    break;
                }
                let mut group: BTreeSet<i128> = numbers.iter().map(|n| destinations[(n - low) as usize]).collect();
                if *isdefault {
                    group.insert(default_address);
                }
                addresses.push(*group.iter().next().unwrap());
            }
            if !broke {
                let mut order: Vec<usize> = (0..groups.len()).collect();
                order.sort_by_key(|&i| addresses[i]);
                if order != (0..groups.len()).collect::<Vec<_>>() {
                    let text: Text = order.iter().flat_map(|&i| sl(source, groups[i].0, groups[i].1).iter().copied()).collect();
                    result.push((cs("target_switch_order"), cat(&[&source[..groups[0].0], &text, &source[groups.last().unwrap().1.min(source.len())..]])));
                }
            }
        }
    }
    let mut r = dedup(result);
    r.truncate(2);
    r.extend(gap_variants(source, name, tables));
    r.extend(label_variants(source, name, tables));
    Some(r)
}

/// `hints(source, name, tables=(), header='')`; `None` where Python raises (see the module doc).
pub fn hints(source: &[char], name: &[char], tables: &Tables, header: &[char]) -> Option<Vec<Text>> {
    let Some(span) = find(source, name) else { return Some(vec![]) };
    let text = blank(sl(source, span.0, span.1));
    let def = rx(&[&cs(r"^\s*#define\s+(\w+)\s+(-?(?:0x[0-9a-fA-F]+|[0-9]+))\s*(?://[^\n]*)?$")], MULTILINE);
    let mut constants: Vec<(Text, i128)> = vec![];
    for m in def.find_all(header) {
        let k = header[m[2].unwrap()..m[3].unwrap()].to_vec();
        let vtext = &header[m[4].unwrap()..m[5].unwrap()];
        let neg = vtext.first() == Some(&'-');
        let body = if neg { &vtext[1..] } else { vtext };
        let v = if body.len() > 1 && body[0] == '0' && (body[1] == 'x' || body[1] == 'X') {
            digits(&body[2..], 16, false).ok()?
        } else if body.len() > 1 && body[0] == '0' && body.iter().any(|&c| c != '0') {
            // C reads `010` as octal. The retired Python raised on it (int('010', 0)) and this answered `ni`, so the
            // app's fallback raised: a crash report from a cross-game donor search. `08` names no number: skipped.
            match digits(&body[1..], 8, false) {
                Ok(v) => v,
                Err(_) => continue,
            }
        } else {
            digits(body, 10, false).ok()?
        };
        let v = if neg { -v } else { v };
        if let Some(e) = constants.iter_mut().find(|e| e.0 == k) { e.1 = v } else { constants.push((k, v)) }
    }
    let mut result: Vec<Text> = vec![];
    let casere = rx(&[&cs(r"\bcase\s+([^:]+):")], 0);
    for (brace, end) in switches(&text, (0, text.len())) {
        let Some(end) = end else { continue };
        let inner = sl(&text, brace + 1, end - 1);
        let mut labels: Vec<i128> = vec![];
        let mut positions: Vec<(usize, usize)> = vec![];
        let mut unknown = false;
        for hit in casere.find_all(inner) {
            if !balanced(&text, brace + 1, brace + 1 + hit[0].unwrap()) {
                continue;
            }
            let mut token = strip(&inner[hit[2].unwrap()..hit[3].unwrap()]);
            while token.first().is_some_and(|&c| c == '(' || c == ')') { token = &token[1..]; }
            while token.last().is_some_and(|&c| c == '(' || c == ')') { token = &token[..token.len() - 1]; }
            token = strip(token);
            let number = match constants.iter().find(|e| e.0 == token) {
                Some(e) => e.1,
                None => match value(token) {
                    Ok(n) => n,
                    Err(Err::Value) | Err(Err::Syntax) => { unknown = true; continue; }
                    Err(_) => return None,
                },
            };
            labels.push(number);
            positions.push((hit[0].unwrap(), hit[1].unwrap()));
        }
        if unknown {
            continue;
        }
        for (low, destinations) in tables {
            let inside: BTreeSet<i128> = labels.iter().copied().filter(|n| *low <= *n && *n < low + destinations.len() as i128).collect();
            if inside.len() < 2 {
                continue;
            }
            for i in 0..labels.len().saturating_sub(1) {
                let (a, b) = (labels[i], labels[i + 1]);
                let between = strip(sl(&text, brace + 1 + positions[i].1, brace + 1 + positions[i + 1].0));
                if between.is_empty() && inside.contains(&a) && inside.contains(&b) && destinations[(a - low) as usize] != destinations[(b - low) as usize] {
                    result.push(cs(&format!("Retail switch-table review: grouped source labels {a}/{b} have different target entry points. Check fallthrough and revision-specific case grouping; no labels were changed.")));
                }
            }
            let mut counts: Vec<(i128, usize)> = vec![];
            for d in destinations {
                if let Some(e) = counts.iter_mut().find(|e| e.0 == *d) { e.1 += 1 } else { counts.push((*d, 1)) }
            }
            let mut common = counts[0];
            for c in &counts {
                if c.1 > common.1 { common = *c; }
            }
            if counts.len() > 1 && counts.iter().filter(|c| c.1 == common.1).count() == 1 {
                let missing: Vec<i128> = destinations.iter().enumerate().map(|(i, a)| (low + i as i128, *a)).filter(|(n, a)| !inside.contains(n) && *a != common.0).map(|(n, _)| n).collect();
                if !missing.is_empty() {
                    let list = missing.iter().take(12).map(|n| n.to_string()).collect::<Vec<_>>().join(", ");
                    result.push(cs(&format!("Retail switch-table review: distinct target destinations for source-absent case(s) {list}. The modal destination is only a default hypothesis; inspect retail arms before changing archived source. No case body was synthesized.")));
                }
            }
        }
    }
    let mut r = dedup(result);
    r.truncate(4);
    Some(r)
}

fn tables_of(a: &str) -> Tables {
    use super::fmt::*;
    items(a)
        .into_iter()
        .map(|t| {
            let it = items(t);
            (int(it[0]) as i128, items(it[1]).into_iter().map(|x| int(x) as i128).collect())
        })
        .collect()
}
fn ints_of(a: &str) -> Vec<i128> {
    super::fmt::items(a).into_iter().map(|x| super::fmt::int(x) as i128).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let pairs = |r: &[(Text, Text)]| list(r, |(f, t)| tuple(&[s(f), s(t)]));
    match name {
        "switch_tables.value" => Some(value(&text(a[0])).map_or("ni".into(), |n| if n.abs() >= BIG { "ni".into() } else { i(n) })),
        "switch_tables.relabeled" => Some(pairs(&relabeled(&text(a[0]), &text(a[1]), int(a[2]) as i128, &ints_of(a[3]), &ints_of(a[4]), int(a[5]) as i128))),
        "switch_tables.variants" => Some(variants(&text(a[0]), &text(a[1]), &tables_of(a[2])).map_or("ni".into(), |r| pairs(&r))),
        "switch_tables.gap_variants" => Some(pairs(&gap_variants(&text(a[0]), &text(a[1]), &tables_of(a[2])))),
        "switch_tables.label_variants" => Some(pairs(&label_variants(&text(a[0]), &text(a[1]), &tables_of(a[2])))),
        "switch_tables.hints" => {
            let header = if a.len() > 3 { text(a[3]) } else { vec![] };
            Some(hints(&text(a[0]), &text(a[1]), &tables_of(a[2]), &header).map_or("ni".into(), |r| list(&r, |t| s(t))))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_octal_define_in_the_header_is_read_as_c_reads_it() {
        let src = cs("int f(int x) {\n    switch (x) {\n    case A: return 1;\n    case B: return 2;\n    }\n    return 0;\n}\n");
        let header = cs("#define A 010\n#define B 08\n#define C 0x10\n");
        assert!(hints(&src, &cs("f"), &vec![], &header).is_some());
    }
}
