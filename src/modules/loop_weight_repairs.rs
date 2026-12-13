//! loop_weight_repairs.py: bounded legacy-GCC allocation hypotheses (one-shot scopes round loop updates, loads, quotients
//! and counter starts). Public Python-named functions: `variants(source, name, header='', *, focus_lines=(), depths=(1,2,3))`,
//! `quotient_scopes`, `counter_init_scopes`. `local_flow.analyze` is the Rust twin; a flow that is too deep, or a goto to a
//! label the flow does not know, is handed back (`None`, "ni") where Python raises or recurses.
use super::cs;
use super::equal_value_flow::macros_safe;
use super::integer_repair_support::{edit, locals_for, view, View, IDENT, INTEGER, NUMBER};
use super::local_flow::{analyze_checked, Flow};
use super::pattern_repairs::{close, finditer, group, lstrip, re, rstrip, slice, slice_from, span};
use super::wave21a_util::esc;
use crate::scan::{py_isspace, statement_end};
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;
type Cand = (String, Text);

const COUNTER_HOIST: &str = "loop_counter_init_hoist";
const COUNTER_SINK: &str = "loop_counter_init_sink";
const SCOPE: &str = "loop_weight_scope";
const EQUAL: &str = "equal_value_increment";
const UPDATE_LIMIT: usize = 12;
const LIMIT: usize = 18;
const QUOTIENT_LIMIT: usize = 6;
const QUOTIENT_UPDATE_LIMIT: usize = 8;
const QUOTIENT_LOAD_LIMIT: usize = 4;
const COUNTER_INIT_LIMIT: usize = 24;
const SINK_STATEMENTS: usize = 12;

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn balanced(t: &[char]) -> bool {
    let n = |c: char| t.iter().filter(|&&x| x == c).count();
    n('(') == n(')') && n('[') == n(']')
}

fn word(v: &[char]) -> crate::pyre::Regex {
    re(&format!(r"\b{}\b", esc(v)))
}

fn dedupe(v: Vec<Cand>) -> Vec<Cand> {
    let mut out: Vec<Cand> = vec![];
    for x in v {
        if !out.contains(&x) {
            out.push(x);
        }
    }
    out
}

fn scope_wrapper(depth: usize, body: &[char]) -> Text {
    let mut w = cs("/*__repair_loop_weight*/");
    w.extend("do {".repeat(depth).chars());
    w.extend_from_slice(body);
    w.extend("} while (0);".repeat(depth).chars());
    w
}

/// `_without_volatile_scratch(part)`.
fn without_volatile_scratch(part: &View) -> Text {
    let mut text = slice(&part.clean, part.opening, part.end).to_vec();
    let original = text.clone();
    let decl = re(&format!(r"\bvolatile\s+(?:unsigned\s+|signed\s+)?(?:char|short|int|long|[su](?:8|16|32))\s+({IDENT})\s*;"));
    for d in finditer(&decl, &original, 0, original.len()) {
        let n = group(&original, &d, 1).to_vec();
        if finditer(&word(&n), &text, 0, text.len()).len() == 1 {
            text = super::wave31a_util::replace_sub(&text, &original[d[0].unwrap()..d[1].unwrap()], &cs(" "));
        }
    }
    text
}

/// `_enclosing_guard(part, position)`: `(start of the if, its opening brace)`.
fn enclosing_guard(part: &View, position: usize) -> Option<(usize, usize)> {
    let clean = &part.clean;
    let mut best = None;
    let region = slice(clean, part.opening, position);
    for hit in finditer(&re(r"\bif\s*\("), region, 0, region.len()) {
        let start = part.opening + hit[0].unwrap();
        let Some(opening) = (start..clean.len()).find(|&i| clean[i] == '{') else { continue };
        if opening > position {
            continue;
        }
        let Some(p) = (start..clean.len()).find(|&i| clean[i] == '(') else { continue };
        let Some(paren) = close(clean, p, '(', ')').filter(|&x| x != 0) else { continue };
        if !lstrip(rstrip(slice(clean, paren, opening))).is_empty() {
            continue;
        }
        if let Some(end) = close(clean, opening, '{', '}') {
            if end != 0 && end > position {
                best = Some((start, opening));
            }
        }
    }
    best
}

/// `_plain_statement_ends(clean, position, end, limit)`.
fn plain_statement_ends(clean: &[char], mut position: usize, end: usize, limit: usize) -> Vec<usize> {
    let control = re(r"\s*(?:if|else|do|while|for|switch|case|default|goto|return|break|continue)\b|\s*\w+\s*:(?!:)");
    let mut stops = vec![];
    while stops.len() < limit {
        let seg = slice(clean, position, end);
        let lead = lstrip(seg);
        if lead.is_empty() || lead[0] == '{' || lead[0] == '}' || control.match_at(clean, position).is_some() {
            break;
        }
        match statement_end(clean, position as isize, end as isize, &['(', '[', '{'], &[')', ']', '}'], true, false) {
            Some(Some(stop)) => {
                stops.push(stop);
                position = stop;
            }
            _ => break,
        }
    }
    stops
}

/// `_can_hoist(part, flow, guard, variable)`; `None`: Python's `flow.labels[label]` would raise.
fn can_hoist(part: &View, flow: &Option<Flow>, guard: (usize, usize), variable: &[char]) -> Option<bool> {
    let Some(flow) = flow else { return Some(false) };
    if !flow.names.contains(variable) {
        return Some(false);
    }
    let (start, brace) = guard;
    let before = rstrip(slice(&part.clean, part.opening, start));
    if !before.last().map_or(false, |c| ";{}".contains(*c)) {
        return Some(false);
    }
    let Some(condition) = flow.nodes.iter().find(|n| start < n.start && n.start < brace) else { return Some(false) };
    if condition.live.contains(variable) {
        return Some(false);
    }
    let Some(end) = close(&part.clean, brace, '{', '}').filter(|&e| e != 0) else { return Some(false) };
    for (index, label) in &flow.gotos {
        let li = flow.labels.iter().rev().find(|(n, _)| n == label)?.1;
        let l = flow.nodes[li].start;
        let g = flow.nodes[*index].start;
        if brace < l && l < end && !(start <= g && g < end) {
            return Some(false);
        }
    }
    Some(true)
}

/// `_sunk_starts(source, part, hit)`.
fn sunk_starts(source: &[char], part: &View, hit: &[Option<usize>]) -> Vec<Cand> {
    let clean = &part.clean;
    let (hs, he) = span(hit, 0);
    let (vs, _) = span(hit, 2);
    let variable = group(clean, hit, 2).to_vec();
    let text = slice(clean, part.opening, part.end);
    if re(&format!(r"(?&)\s*{}\b", esc(&variable))).search(text, 0).is_some() {
        return vec![];
    }
    if !balanced(slice(clean, part.opening, hs)) {
        return vec![];
    }
    let w = word(&variable);
    let (mut crossed, mut before) = (vec![], he);
    for stop in plain_statement_ends(clean, he, part.end - 1, SINK_STATEMENTS) {
        if w.search(slice(clean, before, stop), 0).is_some() {
            break;
        }
        crossed.push(stop);
        before = stop;
    }
    if crossed.is_empty() {
        return vec![];
    }
    if w.search(slice(clean, *crossed.last().unwrap(), part.end - 1), 0).is_none() {
        return vec![];
    }
    let statement = slice(source, vs, he);
    let lead = slice(source, hs, vs);
    let indent: &[char] = match lead.iter().rposition(|&c| c == '\n') {
        Some(p) => &lead[p + 1..],
        None => lead,
    };
    let last = *crossed.last().unwrap();
    let second = if crossed.len() > 1 { crossed[crossed.len() - 2] } else { last };
    let mut stops = vec![last];
    if second != last {
        stops.push(second);
    }
    stops
        .into_iter()
        .map(|stop| (COUNTER_SINK.to_string(), edit(source, &[(hs, he, vec![]), (stop, stop, cat(&[&cs("\n"), indent, statement]))])))
        .collect()
}

fn line_indent(source: &[char], at: usize) -> Text {
    let ls = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let indent = &source[ls..at.min(source.len())];
    indent[..indent.len() - lstrip(indent).len()].to_vec()
}

/// `counter_init_scopes(source, name, part, declarations)`.
pub fn counter_init_scopes(source: &[char], name: &[char], part: &View, declarations: &BTreeMap<Text, Text>) -> Option<Vec<Cand>> {
    let clean = &part.clean;
    let (mut groups, mut bare, mut sunk): (Vec<Vec<Cand>>, Vec<Cand>, Vec<Cand>) = (vec![], vec![], vec![]);
    let mut flow: Option<Flow> = None;
    let mut checked_flow = false;
    let pattern = re(&format!(r"(?<=[;{{}}])(\s*)({IDENT})\s*=\s*({NUMBER})\s*;"));
    for hit in finditer(&pattern, clean, part.opening, part.end - 1) {
        let variable = group(clean, &hit, 2).to_vec();
        if !declarations.contains_key(&variable) {
            continue;
        }
        let v = esc(&variable);
        let stepped = re(&format!(r"\b{v}\s*(?:\+\+|\+=\s*{NUMBER}\b|=\s*{v}\s*\+\s*{NUMBER}\b)|\+\+\s*{v}\b"));
        let (hs, he) = span(&hit, 0);
        let (vs, _) = span(&hit, 2);
        if stepped.search(slice(clean, he, part.end), 0).is_none() {
            continue;
        }
        if !balanced(slice(clean, part.opening, hs)) {
            continue;
        }
        let statement = slice(source, vs, he).to_vec();
        sunk.extend(sunk_starts(source, part, &hit));
        let mut spans: Vec<(usize, usize, Option<usize>)> = vec![(vs, he, None)];
        if let Some(guard) = enclosing_guard(part, hs) {
            let declared = re(&format!(r"\b(?:{INTEGER})\s+{v}\s*[;=,]")).search(slice(clean, part.opening, guard.0), 0).is_some();
            let between = slice(clean, guard.1 + 1, hs);
            let w = word(&variable);
            if declared
                && w.search(slice(clean, guard.0, guard.1 + 1), 0).is_none()
                && w.search(between, 0).is_none()
                && re(r"\b(?:goto|return|break|continue)\b|\bwhile\b|\bdo\b|\bfor\b").search(between, 0).is_none()
            {
                spans.push((vs, he, Some(guard.0)));
                if !checked_flow {
                    let decls = locals_for(part);
                    flow = match analyze_checked(source, name, Some(&decls), true) {
                        Ok(f) => f,
                        Err(_) => return None,
                    };
                    checked_flow = true;
                }
                if bare.len() < 3 && can_hoist(part, &flow, guard, &variable)? {
                    let moved = guard.0;
                    let indent = line_indent(source, moved);
                    bare.push((COUNTER_HOIST.to_string(), edit(source, &[(moved, moved, cat(&[&statement, &cs("\n"), &indent])), (vs, he, vec![])])));
                }
            }
        }
        let mut per_hit: Vec<Cand> = vec![];
        for &(start, end, moved) in spans.iter().rev() {
            for depth in [3usize, 2, 1] {
                let mut inner = cs(" ");
                inner.extend_from_slice(&statement);
                inner.push(' ');
                let wrapper = scope_wrapper_spaced(depth, &inner);
                match moved {
                    None => per_hit.push((SCOPE.to_string(), edit(source, &[(start, end, wrapper)]))),
                    Some(m) => {
                        let indent = line_indent(source, m);
                        per_hit.push((SCOPE.to_string(), edit(source, &[(m, m, cat(&[&wrapper, &cs("\n"), &indent])), (start, end, vec![])])));
                    }
                }
            }
        }
        groups.push(per_hit);
    }
    let mut out: Vec<Cand> = vec![];
    for rank in 0..groups.iter().map(|g| g.len()).max().unwrap_or(0) {
        for g in &groups {
            if rank < g.len() {
                out.push(g[rank].clone());
            }
        }
    }
    let mut result: Vec<Cand> = dedupe(out);
    result.truncate(COUNTER_INIT_LIMIT);
    result.extend(dedupe(bare));
    let mut s = dedupe(sunk);
    s.truncate(6);
    result.extend(s);
    Some(result)
}

/// `'/*__repair_loop_weight*/' + 'do {' * depth + ' ' + statement + ' ' + '} while (0);' * depth` (`inner` carries the spaces).
fn scope_wrapper_spaced(depth: usize, inner: &[char]) -> Text {
    scope_wrapper(depth, inner)
}

/// `quotient_scopes(source, part, declarations, *, focus_lines=(), depths=(1,2,3))`.
pub fn quotient_scopes(source: &[char], part: &View, declarations: &BTreeSet<Text>, focus_lines: &[i64], depths: &[i64]) -> Vec<Cand> {
    let clean = &part.clean;
    if re(r"\b(?:goto|__attribute__|__declspec|typeof|__typeof__|__extension__)\b|\(\s*\{").search(part.body(), 0).is_some() {
        return vec![];
    }
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=(?!=)([^;{{}}]+);"));
    let bad1 = re(&format!(r"[=?:,#\\]|\+\+|--|\b{IDENT}\s*\("));
    let bad2 = re(r"[^\w\s()+*/%<>&|^~!\[\].-]");
    let mut assignments: Vec<Vec<Option<usize>>> = vec![];
    for hit in finditer(&pattern, clean, part.opening, part.end - 1) {
        let rhs = group(clean, &hit, 2);
        if !declarations.contains(group(clean, &hit, 1)) || !rhs.contains(&'/') {
            continue;
        }
        if bad1.search(rhs, 0).is_some() || bad2.search(rhs, 0).is_some() {
            continue;
        }
        if !balanced(slice(clean, part.opening, hit[0].unwrap())) || !balanced(rhs) {
            continue;
        }
        assignments.push(hit);
    }
    let count_nl = |upto: usize| source[..upto.min(source.len())].iter().filter(|&&c| c == '\n').count() as i64;
    let distance = |hit: &Vec<Option<usize>>| -> i64 {
        let first = count_nl(hit[2].unwrap()) + 1;
        let last = count_nl(hit[1].unwrap()) + 1;
        focus_lines.iter().map(|&n| if first <= n && n <= last { 0 } else { (n - first).abs().min((n - last).abs()) }).min().unwrap_or(i64::MAX)
    };
    let selected: Vec<Vec<Option<usize>>> = if !focus_lines.is_empty() {
        let mut sorted = assignments.clone();
        sorted.sort_by_key(|h| distance(h));
        sorted.into_iter().filter(|h| distance(h) == 0).take(6).collect()
    } else if assignments.len() > 1 {
        vec![assignments[0].clone(), assignments[assignments.len() - 1].clone()]
    } else {
        assignments.clone()
    };
    let pairs: Vec<(&Vec<Option<usize>>, i64)> = if !focus_lines.is_empty() {
        depths.iter().flat_map(|&d| selected.iter().map(move |h| (h, d))).collect()
    } else {
        selected.iter().flat_map(|h| depths.iter().map(move |&d| (h, d))).collect()
    };
    let mut result = vec![];
    for (hit, depth) in pairs {
        if !(1..=3).contains(&depth) {
            continue;
        }
        let depth = depth as usize;
        let (hs, he) = span(hit, 0);
        let ds = hit[2].unwrap();
        let statement = slice(source, ds, he);
        let leading = slice(source, hs, ds);
        let wrapper: Text = if leading.contains(&'\n') && lstrip(leading).is_empty() {
            let indent: Text = leading[leading.iter().rposition(|&c| c == '\n').unwrap() + 1..].to_vec();
            let mut w = leading.to_vec();
            w.extend(cs("/*__repair_loop_weight*/do {\n"));
            w.extend_from_slice(&indent);
            for _ in 0..depth - 1 {
                w.extend(cs("do {\n"));
                w.extend_from_slice(&indent);
            }
            w.extend_from_slice(statement);
            for _ in 0..depth {
                w.push('\n');
                w.extend_from_slice(&indent);
                w.extend(cs("} while (0);"));
            }
            w
        } else {
            scope_wrapper(depth, slice(source, hs, he))
        };
        result.push((SCOPE.to_string(), edit(source, &[(hs, he, wrapper)])));
    }
    result
}

/// `variants(source, name, header='', *, focus_lines=(), depths=(1, 2, 3))`; `None`: hand back to Python.
pub fn variants(source: &[char], name: &[char], header: &[char], focus_lines: &[i64], depths: &[i64]) -> Option<Vec<Cand>> {
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if super::pattern_repairs::find_text(source, &cs("__repair_loop_weight"), 0).is_some() || re(r"__repair_equal_value").search(source, 0).is_some() || re(r"\b(?:volatile|asm|__asm__)\b").search(&without_volatile_scratch(&part), 0).is_some() {
        return Some(vec![]);
    }
    let clean = &part.clean;
    let mut declarations: BTreeMap<Text, Text> = BTreeMap::new();
    for d in locals_for(&part) {
        declarations.insert(d.name(&part).to_vec(), d.type_(&part).to_vec());
    }
    let mut load_declarations: BTreeSet<Text> = declarations.keys().cloned().collect();
    let region = slice(clean, part.opening, part.end);
    for decl in finditer(&re(&format!(r"(?<=[;{{}}])\s*{INTEGER}\s+({IDENT})\s*=")), region, 0, region.len()) {
        load_declarations.insert(group(region, &decl, 1).to_vec());
    }
    let names: Vec<Text> = load_declarations.iter().cloned().collect();
    if !macros_safe(source, header, part.body(), &names) {
        return Some(vec![]);
    }
    let mut updates: Vec<Vec<Option<usize>>> = vec![];
    let pattern = re(&format!(
        r"(?<=[;{{}}])\s*(?:\+\+({IDENT})|({IDENT})\+\+|({IDENT})\s*\+=\s*({IDENT}|1)|({IDENT})\s*=\s*\5\s*\+\s*({IDENT}|1))\s*;"
    ));
    for hit in finditer(&pattern, clean, part.opening, part.end - 1) {
        let variable = [1, 2, 3, 5].iter().find(|&&k| hit[2 * k].is_some()).map(|&k| group(clean, &hit, k).to_vec());
        match variable {
            Some(v) if declarations.contains_key(&v) => updates.push(hit),
            _ => {}
        }
    }
    let mut out: Vec<Cand> = vec![];
    let start_at = updates.len().saturating_sub(3);
    for hit in &updates[start_at..] {
        let (hs, he) = span(hit, 0);
        let mut groups = vec![(hs, he)];
        if let Some(p) = updates.iter().find(|p| p[1].unwrap() == hs) {
            groups.push((p[0].unwrap(), he));
        }
        for (start, end) in groups {
            let statement = slice(source, start, end);
            for depth in [1usize, 3] {
                out.push((SCOPE.to_string(), edit(source, &[(start, end, scope_wrapper(depth, statement))])));
            }
        }
    }
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*({IDENT})\s*;\s*(?:\+\+\s*\2|\2\s*\+\+|\2\s*\+=\s*1)\s*;"));
    for hit in finditer(&pattern, clean, part.opening, part.end - 1) {
        let (earlier, current) = (group(clean, &hit, 1).to_vec(), group(clean, &hit, 2).to_vec());
        let Some(te) = declarations.get(&earlier) else { continue };
        if earlier == current || declarations.get(&current) != Some(te) {
            continue;
        }
        let replacement = cat(&[&cs("/*__repair_equal_value*/\n"), &earlier, &cs(" = "), &current, &cs("; "), &current, &cs(" = "), &earlier, &cs(" + 1;")]);
        out.insert(0, (EQUAL.to_string(), edit(source, &[(hit[0].unwrap(), hit[1].unwrap(), replacement)])));
    }
    let mut loads: Vec<Cand> = vec![];
    let cast = format!(r"(?:\(\s*(?:{IDENT}\s+)*{IDENT}\s*\*\s*\)\s*)?");
    let pattern = re(&format!(r"(?<=[;{{}}])\s*({IDENT})\s*=\s*\*\s*{cast}({IDENT})\s*;"));
    for hit in finditer(&pattern, clean, part.opening, part.end - 1) {
        let (hs, he) = span(&hit, 0);
        let prefix = slice(clean, part.opening, hs);
        if !load_declarations.contains(group(clean, &hit, 1)) || !balanced(prefix) {
            continue;
        }
        for depth in [1usize, 2, 3] {
            loads.push((SCOPE.to_string(), edit(source, &[(hs, he, scope_wrapper(depth, slice(source, hs, he)))])));
        }
        if loads.len() >= 6 {
            break;
        }
    }
    let divisions = quotient_scopes(source, &part, &load_declarations, focus_lines, depths);
    let inits = counter_init_scopes(source, name, &part, &declarations)?;
    let ninits = inits.len();
    if !inits.is_empty() {
        let mut v = inits;
        v.extend(out);
        out = v;
    }
    if !divisions.is_empty() {
        if !focus_lines.is_empty() {
            return Some(divisions.into_iter().take(18).collect());
        }
        let mut r: Vec<Cand> = divisions.into_iter().take(QUOTIENT_LIMIT).collect();
        r.extend(dedupe(out).into_iter().take(QUOTIENT_UPDATE_LIMIT));
        r.extend(dedupe(loads).into_iter().take(QUOTIENT_LOAD_LIMIT));
        return Some(r);
    }
    let mut r: Vec<Cand> = dedupe(out).into_iter().take(UPDATE_LIMIT + ninits).collect();
    r.extend(dedupe(loads).into_iter().take(LIMIT - UPDATE_LIMIT));
    Some(r)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_weight_repairs.variants" => {
            if a.len() != 5 || a.iter().any(|x| *x == "none") || !a[3].starts_with('[') || !a[4].starts_with('[') {
                return Some("ni".into());
            }
            let ints = |x: &str| -> Option<Vec<i64>> { items(x).iter().map(|i| i.parse::<i64>().ok()).collect() };
            let (Some(focus), Some(depths)) = (ints(a[3]), ints(a[4])) else { return Some("ni".into()) };
            let Some(v) = variants(&text(a[0]), &text(a[1]), &text(a[2]), &focus, &depths) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() -> bool {
    py_isspace(' ') && slice_from(&[], 0).is_empty()
}
