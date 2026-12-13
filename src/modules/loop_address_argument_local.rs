//! loop_address_argument_local.py: a stack array's address passed to calls inside a loop, named in a pointer local set
//! before the loop with its siblings.
use super::csource::{blank, find};
use super::{cs, rx};
use crate::pyre::{Regex, MULTILINE};
use std::collections::{BTreeSet, HashSet};

type Text = Vec<char>;
const I: &str = r"[A-Za-z_]\w*";

fn re(p: &str, f: u32) -> Regex {
    rx(&[&cs(p)], f)
}
fn g(m: &[Option<usize>], k: usize) -> (usize, usize) {
    (m[2 * k].unwrap(), m[2 * k + 1].unwrap())
}
fn gt<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    let (a, b) = g(m, k);
    &t[a..b]
}
fn sl(t: &[char], a: usize, b: usize) -> &[char] {
    let (a, b) = (a.min(t.len()), b.min(t.len()));
    if a >= b { &[] } else { &t[a..b] }
}
fn s(t: &[char]) -> String {
    t.iter().collect()
}
/// `text.rfind('\n', 0, end)` for `end >= 0` (-1 when none).
fn rfind_nl(t: &[char], end: usize) -> isize {
    let end = end.min(t.len());
    (0..end).rev().find(|&i| t[i] == '\n').map_or(-1, |i| i as isize)
}

/// `_loops`: `(do-open, body-start, body-end)` of each `do { ... } while` in `[start, end)`.
fn loops(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    for m in re(r"\bdo\s*\{", 0).find_all(sl(clean, start, end)) {
        let opening = start + m[1].unwrap() - 1;
        let mut depth = 0i64;
        for k in opening..end.min(clean.len()) {
            if clean[k] == '{' {
                depth += 1;
            } else if clean[k] == '}' {
                depth -= 1;
                if depth == 0 {
                    out.push((start + m[0].unwrap(), opening + 1, k));
                    break;
                }
            }
        }
    }
    out
}

/// `_enclosing_loops`: each `for (...) {`, `while (...) {` or `do {` whose body holds another loop or a goto-back label.
fn enclosing_loops(clean: &[char], start: usize, end: usize) -> Vec<(usize, usize, usize)> {
    let mut out = vec![];
    let head = re(r"\b(?:do|for\s*\([^;{}()]*;[^;{}()]*;[^{}()]*\)|while\s*\((?:[^(){};]|\([^(){};]*\))*\))\s*\{", 0);
    let label_a = re(&format!(r"^\s*({I})\s*:(?!:)"), MULTILINE);
    let label_b = re(&format!(r"[;{{}}]\s*({I})\s*:(?!:)"), 0);
    let inner_re = re(r"\b(?:do\s*\{|for\s*\(|while\s*\()", 0);
    for m in head.find_all(sl(clean, start, end)) {
        let opening = start + m[1].unwrap() - 1;
        let mut depth = 0i64;
        for k in opening..end.min(clean.len()) {
            if clean[k] == '{' {
                depth += 1;
            } else if clean[k] == '}' {
                depth -= 1;
                if depth == 0 {
                    let body = sl(clean, opening + 1, k);
                    let mut labels: Vec<Text> = label_a.find_all(body).iter().map(|x| gt(body, x, 1).to_vec()).collect();
                    labels.extend(label_b.find_all(body).iter().map(|x| gt(body, x, 1).to_vec()));
                    let inner = inner_re.search(body, 0).is_some()
                        || labels.iter().any(|lab| lab != &cs("default") && re(&format!(r"\bgoto\s+{}\s*;", s(lab)), 0).search(body, 0).is_some());
                    if inner {
                        out.push((start + m[0].unwrap(), opening + 1, k));
                    }
                    break;
                }
            }
        }
    }
    out
}

/// `_pointer_setups`: where the new local's line goes, and the loop line's start.
fn pointer_setups(source: &[char], clean: &[char], do_at: usize) -> (usize, usize) {
    let line_start = (rfind_nl(source, do_at) + 1) as usize;
    let mut last = None;
    let mut k = line_start;
    let first = re(&format!(r"^[ \t]*{I}\s*=\s*&\s*{I}\s*;\s*$"), 0);
    let second = re(&format!(r"^[ \t]*{I}\s*=\s*[^;{{}}]*;\s*$"), 0);
    for _ in 0..4 {
        if k == 0 {
            break; // Python: `clean[prev:0]` is empty and matches neither pattern
        }
        let prev = (rfind_nl(source, k - 1) + 1) as usize;
        let line = sl(clean, prev, k);
        if first.match_at(line, 0).is_some() {
            last = Some(k);
            break;
        }
        if second.match_at(line, 0).is_none() {
            break;
        }
        k = prev;
    }
    (last.unwrap_or(k), line_start)
}

fn element_type(source: &[char], array: &[char]) -> Text {
    let a = s(array);
    let define = re(&format!(r"^#define\s+{a}\s+({I})\s*\["), MULTILINE).search(source, 0);
    let base: Text = match &define {
        Some(d) => gt(source, d, 1).to_vec(),
        None => array.to_vec(),
    };
    match re(&format!(r"^[ \t]*((?:unsigned\s+|signed\s+)?{I})\s+{}\s*\[", s(&base)), MULTILINE).search(source, 0) {
        Some(d) => gt(source, &d, 1).to_vec(),
        None => cs("void"),
    }
}

fn argument(array: &[char]) -> Regex {
    let a = s(array);
    re(&format!(r"(?<=[(,])(\s*)(\(\s*{I}\s*\*\s*\)\s*)?(?:\(\s*&\s*{a}\s*\)|(?&)\s*{a}\b)(?=\s*[,)])"), 0)
}

/// `_call_slot`: `(callee, argument index)` of the call whose argument list holds position `at`.
fn call_slot(clean: &[char], at: usize) -> Option<(Text, usize)> {
    let (mut depth, mut index) = (0i64, 0usize);
    for k in (0..at).rev() {
        match clean[k] {
            ')' => depth += 1,
            '(' => {
                if depth == 0 {
                    let m = re(&format!(r"({I})\s*$"), 0).search(&clean[..k], 0)?;
                    return Some((gt(&clean[..k], &m, 1).to_vec(), index));
                }
                depth -= 1;
            }
            ',' if depth == 0 => index += 1,
            ';' | '{' | '}' => return None,
            _ => {}
        }
    }
    None
}

fn sibling_slots(clean: &[char], start: usize, end: usize) -> HashSet<(Text, usize)> {
    let region = sl(clean, start, end);
    let pointers: HashSet<Text> = re(&format!(r"\b({I})\s*=\s*&\s*{I}\s*;"), 0).find_all(region).iter().map(|m| gt(region, m, 1).to_vec()).collect();
    let mut slots = HashSet::new();
    for m in re(&format!(r"(?<=[(,])\s*(?:\(\s*{I}\s*\*\s*\)\s*)?({I})(?=\s*[,)])"), 0).find_all(region) {
        if pointers.contains(gt(region, &m, 1)) {
            if let Some(slot) = call_slot(clean, start + g(&m, 1).0) {
                slots.insert(slot);
            }
        }
    }
    slots
}

struct Hit {
    start: usize,
    end: usize,
    pre: Text,
    cast: Option<Text>,
}
struct Plan {
    setup_end: usize,
    line_start: usize,
    body_start: usize,
    body_end: usize,
    array: Text,
    hits: Vec<Hit>,
    paired: bool,
}

fn plan_loop(source: &[char], clean: &[char], loop_at: usize, body_start: usize, body_end: usize, siblings: Option<&HashSet<(Text, usize)>>) -> Vec<Plan> {
    let mut plans = vec![];
    let (setup_end, line_start) = pointer_setups(source, clean, loop_at);
    let body = sl(clean, body_start, body_end);
    if siblings.is_some() && re(r"\bdo\s*\{", 0).search(body, 0).is_some() {
        return plans;
    }
    let arrays: BTreeSet<Text> = re(&format!(r"(?&)\s*\(?\s*({I})\b"), 0).find_all(body).iter().map(|m| gt(body, m, 1).to_vec()).collect();
    for array in arrays {
        let hits: Vec<Hit> = argument(&array)
            .find_all(body)
            .iter()
            .filter(|m| call_slot(clean, body_start + m[0].unwrap()).is_some())
            .map(|m| Hit { start: m[0].unwrap(), end: m[1].unwrap(), pre: gt(body, m, 1).to_vec(), cast: m[4].map(|_| gt(body, m, 2).to_vec()) })
            .collect();
        if hits.len() < 2 {
            continue;
        }
        let paired = match siblings {
            Some(sib) => hits.iter().all(|h| call_slot(clean, body_start + h.start).map_or(false, |sl| sib.contains(&sl))),
            None => false,
        };
        plans.push(Plan { setup_end, line_start, body_start, body_end, array, hits, paired });
    }
    plans
}

fn plan(source: &[char], name: &[char]) -> (Option<usize>, Vec<Plan>) {
    let Some((s0, s1)) = find(source, name) else { return (None, vec![]) };
    let clean = blank(source);
    let Some(o) = sl(&clean, s0, s1).iter().position(|&c| c == '{') else { return (None, vec![]) };
    let opening = s0 + o;
    let siblings = sibling_slots(&clean, opening, s1);
    let mut plans = vec![];
    for (do_at, bs, be) in loops(&clean, opening, s1) {
        plans.extend(plan_loop(source, &clean, do_at, bs, be, Some(&siblings)));
    }
    (Some(opening), plans)
}

fn outer_plans(source: &[char], name: &[char]) -> (Option<usize>, Vec<Plan>) {
    let Some((s0, s1)) = find(source, name) else { return (None, vec![]) };
    let clean = blank(source);
    let Some(o) = sl(&clean, s0, s1).iter().position(|&c| c == '{') else { return (None, vec![]) };
    let opening = s0 + o;
    let mut plans = vec![];
    for (at, bs, be) in enclosing_loops(&clean, opening, s1) {
        plans.extend(plan_loop(source, &clean, at, bs, be, None));
    }
    (Some(opening), plans)
}

fn apply(source: &[char], opening: Option<usize>, plans: &[&Plan]) -> Text {
    let clean = blank(source);
    let mut names: HashSet<Text> = re(&format!(r"\b{I}\b"), 0).find_all(&clean).iter().map(|m| gt(&clean, m, 0).to_vec()).collect();
    let mut edits: Vec<(usize, usize, Text)> = vec![];
    let mut decls: Text = vec![];
    for p in plans {
        let mut local: Text = p.array.clone();
        local.extend(cs("_arg"));
        let mut n = 2;
        while names.contains(&local) {
            local = cs(&format!("{}_arg{n}", s(&p.array)));
            n += 1;
        }
        names.insert(local.clone());
        let tail = sl(source, p.line_start, source.len());
        let indent: Text = tail.iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut line = indent;
        line.extend(&local);
        line.extend(cs(" = &"));
        line.extend(&p.array);
        line.extend(cs(";\n"));
        edits.push((p.setup_end, p.setup_end, line));
        for h in &p.hits {
            let mut r = h.pre.clone();
            if let Some(c) = &h.cast {
                r.extend(c);
            }
            r.extend(&local);
            edits.push((p.body_start + h.start, p.body_start + h.end, r));
        }
        decls.extend(cs("  "));
        decls.extend(element_type(source, &p.array));
        decls.extend(cs(" *"));
        decls.extend(&local);
        decls.extend(cs(";\n"));
    }
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut text = source.to_vec();
    for (a, b, new) in edits {
        let mut t = sl(&text, 0, a).to_vec();
        t.extend(new);
        t.extend(sl(&text, b, text.len()));
        text = t;
    }
    let after = match opening {
        Some(o) => text.iter().skip(o).position(|&c| c == '\n').map_or(0, |i| o + i + 1),
        None => 0,
    };
    let mut out = text[..after].to_vec();
    out.extend(decls);
    out.extend(&text[after..]);
    out
}

/// `variants(source, name)`: `[(family, source)]`, at most 20.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let (opening, plans) = plan(source, name);
    let mut out: Vec<(Text, Text)> = plans.iter().map(|p| (cs("loop_address_argument_local"), apply(source, opening, &[p]))).collect();
    let paired: Vec<&Plan> = plans.iter().filter(|p| p.paired).collect();
    if paired.len() > 1 {
        out.insert(0, (cs("loop_address_argument_local_all"), apply(source, opening, &paired)));
    }
    let (outer_opening, mut outer) = outer_plans(source, name);
    outer.sort_by_key(|p| (p.body_end - p.body_start, p.setup_end));
    for p in outer.iter().take(8) {
        out.push((cs("loop_address_argument_local_outer"), apply(source, outer_opening, &[p])));
    }
    out.truncate(20);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::{list, text, tuple};
    match name {
        "loop_address_argument_local.variants" => {
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[super::fmt::s(f), super::fmt::s(t)])))
        }
        _ => None,
    }
}
