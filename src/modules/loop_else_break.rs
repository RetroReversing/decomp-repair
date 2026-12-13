//! loop_else_break.py: a loop whose exit is the `else` of its test, so the compiler leaves the test at the top.
//! Public Python-named function: `variants(source, name)`. Statements come from `goto_structure_repairs::Arena` (lists
//! by id; `s.parts['word']` of a `break`/`continue` is read from the blanked source on demand). Python's `_blocks`
//! order (the list, then the lists of every statement in `walk` order) is kept: `_into_arms` takes the first hit.
use super::csource::{blank, find};
use super::goto_structure_repairs::{Arena, Part};
use super::integer_repair_support::IDENT;
use super::local_load_widths;
use super::pattern_repairs::{close, lstrip, negate, re, re_m, rstrip, slice};
use super::wave21a_util::esc;
use super::wave24a_util::fullmatch;
use crate::scan::py_isspace;

type Text = Vec<char>;

const ONE: &str = "loop_else_break";
pub const ALL: &str = "loop_else_break_all";
const ARMS: &str = "loop_else_break_arms";
const BASE: &str = "loop_else_break_base";
const LIMIT: usize = 6;

type Edit = (usize, usize, Text);

fn cs(s: &str) -> Text {
    s.chars().collect()
}

fn cat(parts: &[&[char]]) -> Text {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

fn strip(t: &[char]) -> &[char] {
    lstrip(rstrip(t))
}

fn text_of(source: &[char], span: (usize, usize)) -> Text {
    strip(slice(source, span.0, span.1)).to_vec()
}

fn parts_of(a: &Arena, s: usize) -> Vec<Part> {
    a.children(s)
}

/// `s.parts['word']` of a `break`/`continue` statement.
fn word(a: &Arena, clean: &[char], s: usize) -> Text {
    let t = lstrip(slice(clean, a.sts[s].start, a.sts[s].end));
    match re(r"\w+").match_at(t, 0) {
        Some(m) => t[..m[1].unwrap()].to_vec(),
        None => vec![],
    }
}

/// `_free(stmts, word)`.
fn free(a: &Arena, clean: &[char], stmts: &[usize], w: &str) -> bool {
    let w0 = w;
    let w = cs(w);
    for &s in stmts {
        let st = &a.sts[s];
        if st.kind == "jump" && word(a, clean, s) == w {
            return true;
        }
        if matches!(st.kind, "do" | "while" | "for") || (st.kind == "switch" && w == cs("break")) {
            continue;
        }
        if parts_of(a, s).iter().any(|p| free(a, clean, &a.lists[p.list], w0)) {
            return true;
        }
    }
    false
}

/// `_between(source, body)`.
fn between(source: &[char], body: &Part) -> Text {
    if body.block {
        slice(source, body.open + 1, body.close - 1).to_vec()
    } else {
        slice(source, body.open, body.close).to_vec()
    }
}

fn is_break(a: &Arena, clean: &[char], part: &Option<Part>) -> bool {
    match part {
        Some(p) => {
            let l = &a.lists[p.list];
            l.len() == 1 && a.sts[l[0]].kind == "jump" && word(a, clean, l[0]) == cs("break")
        }
        None => false,
    }
}

fn not_(condition: &[char]) -> Text {
    match negate(condition) {
        Some(t) if !t.is_empty() => t,
        _ => cat(&[&cs("!("), condition, &cs(")")]),
    }
}

/// `_build(indent, prelude, condition, body, tail='')`.
fn build(indent: &[char], prelude: &[char], condition: &[char], body: &[char], tail: &[char]) -> Text {
    let step = cat(&[indent, &cs("        ")]);
    let mut rows: Vec<&[char]> = body.split(|&c| c == '\n').map(rstrip).collect();
    while rows.first().map_or(false, |r| strip(r).is_empty()) {
        rows.remove(0);
    }
    while rows.last().map_or(false, |r| strip(r).is_empty()) {
        rows.pop();
    }
    let margin = rows.iter().filter(|r| !strip(r).is_empty()).map(|r| r.len() - lstrip(r).len()).min().unwrap_or(0);
    let mut lines: Vec<Text> = rows.iter().map(|r| if strip(r).is_empty() { vec![] } else { cat(&[&step, &r[margin..]]) }).collect();
    if !tail.is_empty() {
        lines.push(cat(&[&step, tail, &cs(";")]));
    }
    let mut out: Vec<Text> = vec![cs("while (1) {")];
    for r in prelude.split(|&c| c == '\n') {
        if !strip(r).is_empty() {
            out.push(cat(&[indent, &cs("    "), strip(r)]));
        }
    }
    out.push(cat(&[indent, &cs("    if ("), condition, &cs(") {")]));
    out.extend(lines);
    out.push(cat(&[indent, &cs("    } else {")]));
    out.push(cat(&[indent, &cs("        break;")]));
    out.push(cat(&[indent, &cs("    }")]));
    out.push(cat(&[indent, &cs("}")]));
    out.join(&['\n'][..])
}

/// `_indent(source, at)`.
fn indent_of(source: &[char], at: usize) -> Text {
    let line = source[..at.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    source[line..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect()
}

/// `_for_parts(condition)`.
fn for_parts(condition: &[char]) -> Option<Vec<Text>> {
    let (mut parts, mut depth, mut last) = (vec![], 0i64, 0usize);
    for (i, &ch) in condition.iter().enumerate() {
        if "([{".contains(ch) {
            depth += 1;
        } else if ")]}".contains(ch) {
            depth -= 1;
        } else if ch == ';' && depth == 0 {
            parts.push(strip(&condition[last..i]).to_vec());
            last = i + 1;
        }
    }
    parts.push(strip(&condition[last..]).to_vec());
    if parts.len() == 3 { Some(parts) } else { None }
}

/// `_prelude(source, stmts)`: `None` when a statement is neither plain nor a fence.
fn prelude(a: &Arena, source: &[char], stmts: &[usize]) -> Option<Text> {
    let mut out: Vec<Text> = vec![];
    for &s in stmts {
        let st = &a.sts[s];
        if st.kind == "simple" {
            out.push(slice(source, st.start, st.end).to_vec());
            continue;
        }
        if st.kind == "block" || (st.kind == "do" && text_of(source, st.cond?) == cs("0")) {
            let body = st.body.as_ref()?;
            let inner = if body.block { prelude(a, source, &a.lists[body.list]) } else { None };
            if let Some(i) = inner {
                out.push(i);
                continue;
            }
        }
        return None;
    }
    Some(out.join(&['\n'][..]))
}

/// `_exit_goto(clean, loop, first)`.
fn exit_goto(a: &Arena, clean: &[char], lp: usize, first: usize) -> Option<Text> {
    let f = &a.sts[first];
    if f.kind != "if" || f.other.is_some() {
        return None;
    }
    let then = f.then.as_ref()?;
    let l = &a.lists[then.list];
    if l.len() != 1 || a.sts[l[0]].kind != "goto" {
        return None;
    }
    let target = a.sts[l[0]].target.clone().unwrap_or_else(|| cs("None"));
    let rest = slice(clean, a.sts[lp].end, clean.len());
    if re(&format!(r"\s*{}\s*:(?!:)", String::from_iter(&target))).match_at(rest, 0).is_some() { Some(target) } else { None }
}

/// `_to_step(source, clean, body, at)`.
fn to_step(a: &Arena, source: &[char], clean: &[char], body: &Part, at: usize) -> Option<Text> {
    if !body.block {
        return None;
    }
    fn collect(a: &Arena, clean: &[char], stmts: &[usize], spots: &mut Vec<(usize, usize)>) {
        for &s in stmts {
            let st = &a.sts[s];
            if st.kind == "jump" && word(a, clean, s) == cs("continue") {
                spots.push((st.start, st.end));
            }
            if matches!(st.kind, "do" | "while" | "for") {
                continue;
            }
            for p in a.children(s) {
                collect(a, clean, &a.lists[p.list], spots);
            }
        }
    }
    let mut spots = vec![];
    collect(a, clean, &a.lists[body.list], &mut spots);
    let (mut label, mut number) = ("repair_step".to_string(), 1);
    while re(&format!(r"\b{label}\b")).search(clean, 0).is_some() {
        number += 1;
        label = format!("repair_step{number}");
    }
    let label = cs(&format!("{label}_{at}"));
    let (low, high) = (body.open + 1, body.close - 1);
    let mut text = slice(source, low, high).to_vec();
    spots.sort();
    for &(start, end) in spots.iter().rev() {
        let w = slice(source, start, end);
        let lead = w.len() - lstrip(w).len();
        text = cat(&[slice(&text, 0, start - low), &w[..lead], &cs("goto "), &label, &cs(";"), super::pattern_repairs::slice_from(&text, end - low)]);
    }
    let last = *a.lists[body.list].last()?;
    let indent = indent_of(source, a.sts[last].start);
    Some(cat(&[rstrip(&text), &cs("\n"), &indent, &label, &cs(":;")]))
}

/// `_loop(source, clean, function, loop)`.
fn loop_edit(a: &Arena, source: &[char], clean: &[char], lp: usize) -> Option<Option<Edit>> {
    let l = &a.sts[lp];
    let body = l.body.as_ref()?;
    let stmts: Vec<usize> = a.lists[body.list].clone();
    let head = text_of(source, l.cond?);
    let indent = indent_of(source, l.start);
    let (init, condition, step): (Text, Text, Text);
    if l.kind == "for" {
        let Some(p) = for_parts(&head) else { return Some(None) };
        init = p[0].clone();
        condition = p[1].clone();
        step = p[2].clone();
    } else {
        init = vec![];
        condition = if head == cs("1") || head == cs("(1)") { vec![] } else { head.clone() };
        step = vec![];
    }
    let mut text: Text;
    if !condition.is_empty() {
        let mut inner = between(source, body);
        if !step.is_empty() && free(a, clean, &stmts, "continue") {
            match to_step(a, source, clean, body, l.start) {
                Some(t) => inner = t,
                None => return Some(None),
            }
        }
        text = build(&indent, &[], &condition, &inner, &step);
    } else {
        if !body.block || stmts.is_empty() {
            return Some(None);
        }
        // `for (init;; step) { if (c) break; ... }`: the step goes to the arm's foot, which a free `continue` would skip,
        // so that shape is declined
        if !step.is_empty() && free(a, clean, &stmts, "continue") {
            return Some(None);
        }
        let first = stmts[0];
        let exit_label = exit_goto(a, clean, lp, first);
        let f = &a.sts[first];
        if f.kind == "if" && f.other.is_none() && (is_break(a, clean, &f.then) || exit_label.is_some()) {
            if exit_label.is_some() && free(a, clean, &stmts[1..], "break") {
                return Some(None);
            }
            let rest = slice(source, f.end, body.close - 1);
            if strip(rest).is_empty() {
                return Some(None);
            }
            text = build(&indent, &[], &not_(&text_of(source, f.cond?)), rest, &step);
        } else {
            if !step.is_empty() {
                return Some(None);
            }
            let lastst = &a.sts[*stmts.last()?];
            if stmts.len() < 2 || !(lastst.kind == "jump" && word(a, clean, *stmts.last()?) == cs("break")) {
                return Some(None);
            }
            let test = &a.sts[stmts[stmts.len() - 2]];
            if test.kind != "if" || test.other.is_some() {
                return Some(None);
            }
            let then = test.then.as_ref()?;
            let tl = &a.lists[then.list];
            if !then.block || tl.len() < 2 {
                return Some(None);
            }
            let last = &a.sts[*tl.last()?];
            if !(last.kind == "jump" && word(a, clean, *tl.last()?) == cs("continue")) {
                return Some(None);
            }
            let Some(pre) = prelude(a, source, &stmts[..stmts.len() - 2]) else { return Some(None) };
            text = build(&indent, &pre, &text_of(source, test.cond?), slice(source, then.open + 1, last.start), &[]);
        }
    }
    if !init.is_empty() {
        text = cat(&[&init, &cs(";\n"), &indent, &text]);
        let before = rstrip(slice(clean, 0, l.start));
        if !before.last().map_or(false, |c| "{};:".contains(*c)) {
            text = cat(&[&cs("{\n"), &indent, &text, &cs("\n"), &indent, &cs("}")]);
        }
    }
    Some(Some((l.start, l.end, text)))
}

/// Python's `_blocks(stmts)`: the list, then the then/other/body lists of every statement in `walk` order.
fn blocks_py(a: &Arena, root: usize) -> Vec<usize> {
    let mut out = vec![root];
    for (s, _) in a.walked(&a.lists[root]) {
        for p in a.children(s) {
            out.push(p.list);
        }
    }
    out
}

/// `_goto_loops(source, clean, function)`.
fn goto_loops(a: &Arena, source: &[char], clean: &[char], root: usize) -> Vec<Edit> {
    let mut out = vec![];
    for list in blocks_py(a, root) {
        let block = &a.lists[list];
        for (at, &label) in block.iter().enumerate() {
            if a.sts[label].kind != "label" {
                continue;
            }
            let Some(found) = (at + 1..block.len()).find(|&i| a.sts[block[i]].kind == "if") else { continue };
            let test = &a.sts[block[found]];
            let btw = &block[at + 1..found];
            let Some(pre) = prelude(a, source, btw) else { continue };
            if test.other.is_some() || free(a, clean, btw, "break") || free(a, clean, btw, "continue") {
                continue;
            }
            let name = a.sts[label].name.clone().unwrap_or_default();
            let Some(then) = test.then.as_ref() else { continue };
            let tl = &a.lists[then.list];
            if !then.block || tl.len() < 2 {
                continue;
            }
            let last = &a.sts[*tl.last().unwrap()];
            if last.kind != "goto" || last.target.as_deref() != Some(&name[..]) || a.gotos(&a.lists[root], Some(&name)).len() != 1 {
                continue;
            }
            let kept = &tl[..tl.len() - 1];
            if free(a, clean, kept, "break") || free(a, clean, kept, "continue") {
                continue;
            }
            let Some(cond) = test.cond else { continue };
            let body = slice(source, then.open + 1, last.start);
            let indent = indent_of(source, test.start);
            let txt = build(&indent, &pre, &text_of(source, cond), body, &[]);
            let line = source[..a.sts[label].start.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
            if strip(slice(source, line, a.sts[label].start)).is_empty() {
                out.push((line, test.end, cat(&[&indent, &txt])));
            } else {
                out.push((a.sts[label].start, test.end, txt));
            }
        }
    }
    out
}

struct Parsed {
    found: Vec<Edit>,
    clean: Text,
    arena: Arena,
    root: usize,
    opening: usize,
    end: usize,
}

/// `_edits(source, name)`: `None` when the function cannot be located or parsed.
fn edits(source: &[char], name: &[char]) -> Option<Parsed> {
    let span = find(source, name)?;
    let mut clean = blank(source);
    let opening = (span.0..span.1.min(clean.len())).find(|&i| clean[i] == '{')?;
    let end = close(&clean, opening, '{', '}').filter(|&e| e != 0)?;
    if re(r"\b(?:setjmp|longjmp|asm|__asm__)\b").search(slice(&clean, opening, end), 0).is_some() {
        return None;
    }
    let mut arena = Arena::empty();
    let root = match arena.parse(&clean, opening + 1, end - 1) {
        Ok(root) => root,
        Err(_) => {
            // a statement macro written without its `;` (`ROW88(p)` on a line of its own, as a saved best spells a repeated
            // block): read the line's newline as the `;` it stands for, which keeps every offset
            let lines = re_m(r"^([ \t]*[A-Z][A-Z0-9_]*[ \t]*\((?:[^;{}\n])*\)[ \t]*)\n").find_all(&clean);
            for m in lines {
                if let Some(stop) = m[1] {
                    clean[stop - 1] = ';';
                }
            }
            arena = Arena::empty();
            match arena.parse(&clean, opening + 1, end - 1) {
                Ok(root) => root,
                Err(_) => return None,
            }
        }
    };
    let mut found: Vec<Edit> = vec![];
    for (s, _) in arena.walked(&arena.lists[root].clone()) {
        if matches!(arena.sts[s].kind, "for" | "while") {
            if let Some(e) = loop_edit(&arena, source, &clean, s)? {
                found.push(e);
            }
        }
    }
    found.extend(goto_loops(&arena, source, &clean, root));
    found.sort();
    Some(Parsed { found, clean, arena, root, opening, end })
}

/// `_apply(source, edits)`.
fn apply(source: &[char], edits: &[Edit]) -> Text {
    let mut sorted = edits.to_vec();
    sorted.sort();
    let mut text = source.to_vec();
    for (start, end, t) in sorted.iter().rev() {
        text = cat(&[slice(&text, 0, *start), t, super::pattern_repairs::slice_from(&text, *end)]);
    }
    text
}

fn disjoint(edits: &[Edit]) -> Vec<Edit> {
    let (mut kept, mut reach) = (vec![], 0usize);
    let mut first = true;
    for e in edits {
        if first || e.0 >= reach {
            kept.push(e.clone());
            reach = e.1;
            first = false;
        }
    }
    kept
}

/// `_into_arms(source, name)`.
fn into_arms(source: &[char], name: &[char]) -> Option<Text> {
    let p = edits(source, name)?;
    let (a, clean) = (&p.arena, &p.clean);
    for list in blocks_py(a, p.root) {
        let block = &a.lists[list];
        for w in block.windows(2) {
            let (store, test) = (&a.sts[w[0]], &a.sts[w[1]]);
            if store.kind != "simple" || test.kind != "if" || test.other.is_none() {
                continue;
            }
            let t = slice(clean, store.start, store.end);
            let Some(m) = fullmatch(&format!(r"({IDENT})\s*=\s*(-?(?:0x[0-9A-Fa-f]+|\d+))\s*;"), t) else { continue };
            let v = t[m[2].unwrap()..m[3].unwrap()].to_vec();
            let (then, other) = (test.then.as_ref()?, test.other.as_ref()?);
            if !(then.block && other.block) {
                continue;
            }
            let ev = esc(&v);
            let whole = slice(clean, p.opening, p.end);
            if re(&format!(r"\b{ev}\b")).search(&text_of(clean, test.cond?), 0).is_some()
                || re(&format!(r"(?&)\s*{ev}\b")).search(whole, 0).is_some()
                || re(&format!(r"\n\s*[^\n;{{}}()=]*\b{ev}\s*(?:=[^=;]*)?;")).search(slice(clean, p.opening, store.start), 0).is_none()
            {
                continue;
            }
            let statement = slice(source, store.start, store.end);
            let mut es: Vec<Edit> = vec![(store.start, test.start, vec![])];
            for arm in [then, other] {
                let l = &a.lists[arm.list];
                let indent = if let Some(&f) = l.first() { indent_of(source, a.sts[f].start) } else { cat(&[&indent_of(source, test.start), &cs("    ")]) };
                es.push((arm.open + 1, arm.open + 1, cat(&[&cs("\n"), &indent, statement])));
            }
            return Some(apply(source, &es));
        }
    }
    None
}

fn unbased(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    let base = cs("symbol_base_inline");
    for _ in 0..LIMIT {
        let child = local_load_widths::variants(&source, name).into_iter().find(|(f, _)| *f == base).map(|(_, t)| t);
        match child {
            Some(c) => source = c,
            None => break,
        }
    }
    source
}

fn every(source: &[char], name: &[char]) -> Text {
    let mut source = source.to_vec();
    for _ in 0..LIMIT {
        let Some(p) = edits(&source, name) else { break };
        if p.found.is_empty() {
            break;
        }
        source = apply(&source, &disjoint(&p.found));
    }
    source
}

/// `variants(source, name)`. `None` ("ni") when a statement lacks a part Python would index.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let Some(parsed) = edits(source, name) else { return Some(vec![]) };
    let found = disjoint(&parsed.found);
    if found.is_empty() {
        return Some(vec![]);
    }
    let mut out: Vec<(String, Text)> = vec![];
    let all = every(source, name);
    let moved = into_arms(&all, name);
    if found.len() > 1 || all != apply(source, &found) {
        out.push((ALL.to_string(), all.clone()));
    }
    let ub = unbased(&all, name);
    if ub != all {
        out.push((BASE.to_string(), ub));
    }
    if let Some(m) = moved {
        if !m.is_empty() {
            out.push((ARMS.to_string(), m));
        }
    }
    for e in &found {
        out.push((ONE.to_string(), apply(source, std::slice::from_ref(e))));
    }
    let mut kept: Vec<(String, Text)> = vec![];
    let mut seen: Vec<Text> = vec![source.to_vec()];
    for (f, t) in out {
        if !seen.contains(&t) {
            seen.push(t.clone());
            kept.push((f, t));
        }
    }
    kept.truncate(LIMIT);
    Some(kept)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "loop_else_break.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let Some(v) = variants(&text(a[0]), &text(a[1])) else { return Some("ni".into()) };
            Some(list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)])))
        }
        _ => None,
    }
}

#[allow(dead_code)]
fn unused() -> bool {
    py_isspace(' ')
}
