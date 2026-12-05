//! guard_exit_switch.py: a run of `if (v == K) { ...; break; }` guards on one value, and the code after them, written as
//! the `switch` it was.
//!
//! `None` / `ni` (keep the Python): `c_scan.enclosing_block` / `header_before` hand over (Python raises `IndexError`).
use super::c_scan::{enclosing_block, header_before};
use super::csource::strip;
use super::escape;
use super::integer_repair_support::{edit, view, View, IDENT, NUMBER};
use super::pattern_repairs::{finditer, group, lstrip, re, rstrip, span, Edit};
use super::wave6m_util::*;
use crate::pyre::{Regex, DOTALL};
use std::sync::OnceLock;

const FAMILY: &str = "guard_exit_switch";
const LIMIT: usize = 8;

type R<T> = Result<T, ()>;

fn s(t: &[char]) -> String {
    t.iter().collect()
}

fn guard_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| super::pattern_repairs::re(&format!(r"\bif\s*\(\s*({IDENT})\s*==\s*({NUMBER})\s*\)\s*\{{")))
}

fn tokens_re() -> &'static Regex {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| super::pattern_repairs::re(r"[{}]|\bcase\b[^:;{}]*:|\bdefault\s*:"))
}

/// `c_scan.close(clean, opening)` with its default braces: the index of the closing `}` or -1.
fn brace_close(clean: &[char], opening: usize) -> isize {
    super::c_scan::close(clean, opening as isize, &['{'], &['}']).unwrap_or(-1)
}

#[derive(Clone)]
struct Guard {
    name: Text,
    constant: Text,
    body_start: usize,
    body_end: usize,
    is_break: bool,
    end: usize,
}

/// `_guard(clean, at)`.
fn guard(clean: &[char], at: usize) -> Option<Guard> {
    let hit = guard_re().match_at(clean, at)?;
    let opening = hit[1].unwrap() - 1;
    let closing = brace_close(clean, opening);
    if closing < 0 {
        return None;
    }
    let closing = closing as usize;
    let body = rstrip(&clean[opening + 1..closing]).to_vec();
    if re(r"\s*else\b").match_at(&clean[(closing + 1).min(clean.len())..], 0).is_some() {
        return None;
    }
    let last = re(r"(?:^|[;{}])\s*(break\s*;|return\b[^;{}]*;)$").search(&body, 0)?;
    let is_break = group(&body, &last, 1).starts_with(&chars("break"));
    let constant: Text = group(clean, &hit, 2).iter().copied().filter(|&c| c != ' ').collect();
    Some(Guard { name: group(clean, &hit, 1).to_vec(), constant, body_start: opening + 1, body_end: closing, is_break, end: closing + 1 })
}

/// `_region_end(clean, at, limit)`.
fn region_end(clean: &[char], at: usize, limit: usize) -> (usize, bool) {
    if at > limit.min(clean.len()) {
        return (limit, false);
    }
    let mut depth = 0;
    for hit in finditer(tokens_re(), clean, at, limit) {
        let (a, b) = span(&hit, 0);
        let token = &clean[a..b];
        if token == ['{'] {
            depth += 1;
        } else if token == ['}'] {
            if depth == 0 {
                return (a, false);
            }
            depth -= 1;
        } else if depth == 0 {
            return (a, true);
        }
    }
    (limit, false)
}

fn rfind_range(t: &[char], ch: char, end: usize) -> isize {
    let end = end.min(t.len());
    (0..end).rev().find(|&i| t[i] == ch).map_or(-1, |i| i as isize)
}

/// `_indent(source, at)`.
fn indent_of(source: &[char], at: usize) -> Text {
    let line = &source[(rfind_range(source, '\n', at) + 1) as usize..at];
    line.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect()
}

struct Run {
    start: usize,
    guards: Vec<Guard>,
    tail_end: usize,
    is_break: bool,
}

/// `_runs(part)`.
fn runs_of(part: &View) -> R<Vec<Run>> {
    let clean = &part.clean;
    let mut runs: Vec<Run> = vec![];
    let mut seen: Vec<usize> = vec![];
    for hit in finditer(guard_re(), clean, part.opening, part.end) {
        let start = span(&hit, 0).0;
        if seen.contains(&start) {
            continue;
        }
        let before = rstrip(&clean[..start]);
        if before.is_empty() || !";{}:".contains(*before.last().unwrap()) || re(r"\belse$").search(before, 0).is_some() {
            continue;
        }
        let mut guards: Vec<Guard> = vec![];
        let mut at = start;
        loop {
            let Some(one) = guard(clean, at) else { break };
            if !guards.is_empty() && (one.name != guards[0].name || one.is_break != guards[0].is_break) {
                break;
            }
            if guards.iter().any(|o| o.constant == one.constant) {
                break;
            }
            let next = one.end;
            guards.push(one);
            seen.push(at);
            at = clean.len() - lstrip(&clean[next.min(clean.len())..]).len();
        }
        if guards.len() < 2 {
            continue;
        }
        let name = guards[0].name.clone();
        let is_break = guards[0].is_break;
        let opening = enclosing_block(clean, start as isize, part.opening as isize).ok_or(())?;
        if opening < 0 {
            continue;
        }
        let (tail_end, labelled) = region_end(clean, guards.last().unwrap().end, part.end);
        if is_break {
            let header = header_before(clean, opening).ok_or(())?;
            if re(r"switch\s*\(").match_at(&header, 0).is_none() {
                continue;
            }
        } else if opening as usize != part.opening || labelled || Some(tail_end as isize) != super::c_scan::close(clean, part.opening as isize, &['{'], &['}']) {
            continue;
        }
        let e = s(&escape(&name));
        let joined: Text = guards.iter().flat_map(|g| clean[g.body_start..g.body_end].iter().copied()).collect();
        let pat = format!(r"\b{e}\s*(?:[-+*/%&|^]|<<|>>)?=(?!=)|(?:\+\+|--)\s*{e}\b|\b{e}\s*(?:\+\+|--)");
        if re(&pat).search(&joined, 0).is_some() {
            continue;
        }
        runs.push(Run { start, guards, tail_end, is_break });
    }
    Ok(runs)
}

fn lines_of(t: &[char]) -> Vec<Text> {
    t.split(|&c| c == '\n').map(|l| l.to_vec()).collect()
}

/// `_block_text(source, lo, hi, indent)`.
fn block_text(source: &[char], lo: usize, hi: usize, indent: &[char]) -> Text {
    let region = if lo < hi { &source[lo.min(source.len())..hi.min(source.len())] } else { &source[0..0] };
    let mut lines: Vec<Text> = lines_of(region).iter().map(|l| rstrip(l).to_vec()).collect();
    while !lines.is_empty() && strip(&lines[0]).is_empty() {
        lines.remove(0);
    }
    while !lines.is_empty() && strip(lines.last().unwrap()).is_empty() {
        lines.pop();
    }
    let width = lines.iter().filter(|l| !strip(l).is_empty()).map(|l| l.len() - lstrip(l).len()).min().unwrap_or(0);
    let mut out: Vec<Text> = vec![];
    for line in &lines {
        if strip(line).is_empty() {
            out.push(vec![]);
        } else {
            let mut t = indent.to_vec();
            t.extend_from_slice(&line[width..]);
            out.push(t);
        }
    }
    join_nl(&out)
}

fn join_nl(lines: &[Text]) -> Text {
    join_lines(lines)
}

/// `_assignment(part, start, name)`: `(start, end, expression)`.
fn assignment(part: &View, start: usize, name: &[char]) -> Option<(usize, usize, Text)> {
    let clean = &part.clean;
    let before = rstrip(&clean[..start]);
    if before.last() != Some(&';') {
        return None;
    }
    let n = before.len();
    let head = [';', '{', '}', ':'].iter().map(|&c| rfind_range(before, c, n - 1)).max().unwrap();
    let statement = &clean[(head + 1) as usize..n];
    let e = s(&escape(name));
    let pat = crate::modules::rx(&[&chars(&format!(r"\s*{e}\s*=(?!=)\s*(.+);$"))], DOTALL);
    let hit = pat.match_at(statement, 0)?;
    let expr = group(statement, &hit, 1);
    if !expr.contains(&'(') || re(&format!(r"{IDENT}\s*\(")).search(expr, 0).is_none() {
        return None;
    }
    let lo = (head + 1) as usize + span(&hit, 1).0;
    let hi = (head + 1) as usize + span(&hit, 1).1;
    Some(((head + 1) as usize + (statement.len() - lstrip(statement).len()), n, strip(&part.source[lo..hi]).to_vec()))
}

/// `_rewrite(part, run, inline)`: `None` is Python's `None`.
fn rewrite_run(part: &View, run: &Run, inline: bool) -> Option<Vec<Edit>> {
    let source = &part.source;
    let name = &run.guards[0].name;
    let indent = indent_of(source, run.start);
    let mut head = name.clone();
    let mut edits: Vec<Edit> = vec![];
    if inline {
        let (mut lo, mut hi, expression) = assignment(part, run.start, name)?;
        let e = s(&escape(name));
        let word = re(&format!(r"\b{e}\b"));
        let mut ranges: Vec<(usize, usize)> = run.guards.iter().map(|g| (g.body_start, g.body_end)).collect();
        ranges.push((run.guards.last().unwrap().end, run.tail_end));
        if ranges.iter().any(|&(a, b)| word.search(super::pattern_repairs::slice(&part.clean, a, b), 0).is_some()) {
            return None;
        }
        let line = (rfind_range(source, '\n', lo) + 1) as usize;
        if strip(&source[line..lo]).is_empty() && source.get(hi) == Some(&'\n') {
            lo = line;
            hi += 1;
        }
        head = expression;
        edits.push((lo, hi, vec![]));
    }
    let mut lines: Vec<Text> = vec![cat(&[&chars("switch ("), &head, &chars(") {")])];
    let deeper = cat(&[&indent, &chars("    ")]);
    for g in &run.guards {
        lines.push(cat(&[&indent, &chars("case "), &g.constant, &chars(":")]));
        lines.push(block_text(source, g.body_start, g.body_end, &deeper));
    }
    let rest = block_text(source, run.guards.last().unwrap().end, run.tail_end, &deeper);
    lines.push(cat(&[&indent, &chars("default:")]));
    if !rest.is_empty() {
        lines.push(rest);
    }
    lines.push(cat(&[&indent, &chars("}")]));
    if run.is_break {
        lines.push(cat(&[&indent, &chars("break;")]));
    }
    let g_end = run.guards.last().unwrap().end;
    let trailing = super::pattern_repairs::slice(source, g_end, run.tail_end);
    let keep = &trailing[rstrip(trailing).len()..];
    let mut text = join_lines(&lines);
    if keep.is_empty() {
        text.push('\n');
    } else {
        text.extend_from_slice(keep);
    }
    edits.push((run.start, run.tail_end, text));
    Some(edits)
}

/// `_drop_unused(source, name, part_name)`.
fn drop_unused(source: &[char], name: &[char], part_name: &[char]) -> Text {
    let Some(part) = view(source, part_name) else { return source.to_vec() };
    let e = s(&escape(name));
    let inner = super::pattern_repairs::slice(&part.clean, part.opening, part.end);
    if re(&format!(r"\b{e}\b")).find_all(inner).len() != 1 {
        return source.to_vec();
    }
    let pat = re(&format!(r"\n[ \t]*(?:(?:unsigned|signed|const|volatile)\s+)*{IDENT}\s+{e}\s*;[ \t]*(?=\n)"));
    let end = part.end.min(part.clean.len());
    match pat.search(&part.clean[..end], part.opening) {
        Some(h) => edit(source, &[(h[0].unwrap(), h[1].unwrap(), vec![])]),
        None => source.to_vec(),
    }
}

/// `variants(source, name)`; `None` keeps the Python.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    let runs = runs_of(&part).ok()?;
    if runs.is_empty() {
        return Some(vec![]);
    }
    let mut results: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    let mut offer = |edits: &[Edit], names: &[Text]| {
        if edits.is_empty() {
            return;
        }
        let mut text = edit(source, edits);
        for local in names {
            text = drop_unused(&text, local, name);
        }
        if !seen.contains(&text) {
            seen.push(text.clone());
            results.push((FAMILY.to_string(), text));
        }
    };
    let plain: Vec<Option<Vec<Edit>>> = runs.iter().map(|r| rewrite_run(&part, r, false)).collect();
    let inlined: Vec<Option<Vec<Edit>>> = runs.iter().map(|r| rewrite_run(&part, r, true)).collect();
    if runs.len() > 1 {
        let all_plain: Vec<Edit> = plain.iter().flat_map(|e| e.clone().unwrap_or_default()).collect();
        offer(&all_plain, &[]);
        if inlined.iter().all(|e| e.as_ref().is_some_and(|v| !v.is_empty())) {
            let mut names: Vec<Text> = vec![];
            for r in &runs {
                if !names.contains(&r.guards[0].name) {
                    names.push(r.guards[0].name.clone());
                }
            }
            let all_inl: Vec<Edit> = inlined.iter().flat_map(|e| e.clone().unwrap()).collect();
            offer(&all_inl, &names);
        }
    }
    for ((run, p), i) in runs.iter().zip(&plain).zip(&inlined) {
        offer(p.as_deref().unwrap_or(&[]), &[]);
        if let Some(i) = i {
            if !i.is_empty() {
                offer(i, &[run.guards[0].name.clone()]);
            }
        }
    }
    results.truncate(LIMIT);
    Some(results)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "guard_exit_switch.variants" => Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[super::fmt::s(&chars(f)), super::fmt::s(t)])))),
        _ => None,
    }
}
