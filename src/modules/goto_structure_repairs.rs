//! goto_structure_repairs.py: m2c's backward and forward `goto`s written as the loops and `else`s they came from.
//! Public Python-named functions: `variants`. Statements live in an arena (`Arena`): a statement list has an id, so the
//! module's `is` comparisons (a list, a switch statement) are id comparisons. A `ValueError('unparsed')` is the empty answer,
//! as the Python's `variants` catches it; other Python errors do not arise on the paths ported.
use super::csource::{blank, find, splitlines_keep, strip};
use super::pattern_repairs::{close, close_paren, find_text, finditer, group, negate, re, re_m, rstrip, slice, slice_from};
use super::wave24a_util::{esc, fullmatch, st};
use crate::pyre::Regex;
use crate::scan::py_isspace;
use std::collections::{BTreeSet, HashMap};

type Text = Vec<char>;
type Out = Vec<(&'static str, Text)>;

const RELOCATE_FAMILY: &str = "goto_relocated_case_tail";
const NESTED_ENTRY_FAMILY: &str = "goto_nested_entry_else";
const IDENT: &str = r"[A-Za-z_]\w*";

fn ch(s: &str) -> Text {
    s.chars().collect()
}
fn is_loop(kind: &str) -> bool {
    matches!(kind, "do" | "while" | "for" | "switch")
}

#[derive(Clone)]
pub struct Part {
    pub block: bool,
    pub list: usize,
    pub open: usize,
    pub close: usize,
}

pub struct St {
    pub kind: &'static str,
    pub start: usize,
    pub end: usize,
    pub name: Option<Text>,
    pub target: Option<Text>,
    pub cond: Option<(usize, usize)>,
    pub then: Option<Part>,
    pub other: Option<Part>,
    pub body: Option<Part>,
}

pub struct Arena {
    pub sts: Vec<St>,
    pub lists: Vec<Vec<usize>>,
}

pub struct Unparsed;

fn skip(text: &[char], mut i: usize, end: usize) -> usize {
    while i < end && matches!(text[i], ' ' | '\t' | '\r' | '\n') {
        i += 1;
    }
    i
}

fn simple_end(text: &[char], mut i: usize, end: usize) -> Option<usize> {
    let mut depth = 0i64;
    while i < end {
        match text[i] {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => {
                depth -= 1;
                if depth < 0 {
                    return None;
                }
            }
            ';' if depth == 0 => return Some(i + 1),
            _ => {}
        }
        i += 1;
    }
    None
}

impl Arena {
    pub fn empty() -> Arena {
        Arena { sts: vec![], lists: vec![] }
    }
    fn add(&mut self, s: St) -> usize {
        self.sts.push(s);
        self.sts.len() - 1
    }
    pub fn new_list(&mut self, v: Vec<usize>) -> usize {
        self.lists.push(v);
        self.lists.len() - 1
    }
    fn mk(kind: &'static str, start: usize, end: usize) -> St {
        St { kind, start, end, name: None, target: None, cond: None, then: None, other: None, body: None }
    }

    /// `_body(text, i, end)`: `(part, end)`.
    fn body(&mut self, text: &[char], i: usize, end: usize) -> Result<Option<(Part, usize)>, Unparsed> {
        let i = skip(text, i, end);
        if i < end && text[i] == '{' {
            let c = close(text, i, '{', '}').filter(|&c| c != 0);
            let Some(c) = c else { return Ok(None) };
            if c > end {
                return Ok(None);
            }
            let list = self.parse(text, i + 1, c - 1)?;
            return Ok(Some((Part { block: true, list, open: i, close: c }, c)));
        }
        let Some(one) = self.statement(text, i, end)? else { return Ok(None) };
        let e = self.sts[one].end;
        let list = self.new_list(vec![one]);
        Ok(Some((Part { block: false, list, open: self.sts[one].start, close: e }, e)))
    }

    pub fn statement(&mut self, text: &[char], i: usize, end: usize) -> Result<Option<usize>, Unparsed> {
        let i = skip(text, i, end);
        if i >= end {
            return Ok(None);
        }
        let rest = slice(text, i, end);
        if let Some(m) = re(r"(case\b[^:\n]*|default)\s*:(?!:)").match_at(rest, 0) {
            return Ok(Some(self.add(Arena::mk("case", i, i + m[1].unwrap()))));
        }
        if let Some(m) = re(&format!(r"({IDENT})\s*:(?!:)")).match_at(rest, 0) {
            let n = group(rest, &m, 1);
            if n != ch("default").as_slice() {
                let mut s = Arena::mk("label", i, i + m[1].unwrap());
                s.name = Some(n.to_vec());
                return Ok(Some(self.add(s)));
            }
        }
        if let Some(m) = re(r"if\s*\(").match_at(rest, 0) {
            let cond_open = i + m[1].unwrap() - 1;
            let Some(cond_close) = close_paren(text, cond_open).filter(|&c| c != 0) else { return Ok(None) };
            let Some((then, after)) = self.body(text, cond_close, end)? else { return Ok(None) };
            let mut after = after;
            let j = skip(text, after, end);
            let mut other = None;
            if re(r"else\b").match_at(slice(text, j, end), 0).is_some() {
                let Some((o, a)) = self.body(text, j + 4, end)? else { return Ok(None) };
                other = Some(o);
                after = a;
            }
            let mut s = Arena::mk("if", i, after);
            s.cond = Some((cond_open + 1, cond_close - 1));
            s.then = Some(then);
            s.other = other;
            return Ok(Some(self.add(s)));
        }
        if re(r"do\b").match_at(rest, 0).is_some() {
            let m = re(r"do\b").match_at(rest, 0).unwrap();
            let Some((body, after)) = self.body(text, i + m[1].unwrap(), end)? else { return Ok(None) };
            let Some(tail) = re(r"\s*while\s*\(").match_at(slice(text, after, end), 0) else { return Ok(None) };
            let cond_open = after + tail[1].unwrap() - 1;
            let cond_close = close_paren(text, cond_open).filter(|&c| c != 0);
            let semi = match cond_close {
                Some(c) => re(r"\s*;").match_at(slice(text, c, end), 0),
                None => None,
            };
            let Some(semi) = semi else { return Ok(None) };
            let cc = cond_close.unwrap();
            let mut s = Arena::mk("do", i, cc + semi[1].unwrap());
            s.body = Some(body);
            s.cond = Some((cond_open + 1, cc - 1));
            return Ok(Some(self.add(s)));
        }
        if let Some(m) = re(r"(while|for|switch)\s*\(").match_at(rest, 0) {
            let kind: &'static str = match st(group(rest, &m, 1)).as_str() {
                "while" => "while",
                "for" => "for",
                _ => "switch",
            };
            let cond_open = i + m[1].unwrap() - 1;
            let Some(cond_close) = close_paren(text, cond_open).filter(|&c| c != 0) else { return Ok(None) };
            let Some((body, after)) = self.body(text, cond_close, end)? else { return Ok(None) };
            let mut s = Arena::mk(kind, i, after);
            s.body = Some(body);
            s.cond = Some((cond_open + 1, cond_close - 1));
            return Ok(Some(self.add(s)));
        }
        if rest[0] == '{' {
            let Some(c) = close(text, i, '{', '}').filter(|&c| c != 0) else { return Ok(None) };
            let list = self.parse(text, i + 1, c - 1)?;
            let mut s = Arena::mk("block", i, c);
            s.body = Some(Part { block: true, list, open: i, close: c });
            return Ok(Some(self.add(s)));
        }
        let Some(stop) = simple_end(text, i, end) else { return Ok(None) };
        let kind = if re(r"goto\b").match_at(rest, 0).is_some() {
            "goto"
        } else if re(r"(break|continue)\s*;").match_at(rest, 0).is_some() {
            "jump"
        } else {
            "simple"
        };
        let target = re(&format!(r"goto\s+({IDENT})")).match_at(rest, 0).map(|m| group(rest, &m, 1).to_vec());
        let mut s = Arena::mk(kind, i, stop);
        s.target = target;
        Ok(Some(self.add(s)))
    }

    pub fn parse(&mut self, text: &[char], start: usize, end: usize) -> Result<usize, Unparsed> {
        let mut stmts = vec![];
        let mut i = start;
        loop {
            i = skip(text, i, end);
            if i >= end {
                return Ok(self.new_list(stmts));
            }
            let Some(s) = self.statement(text, i, end)? else { return Err(Unparsed) };
            stmts.push(s);
            i = self.sts[s].end;
        }
    }

    pub fn children(&self, s: usize) -> Vec<Part> {
        let st = &self.sts[s];
        [&st.then, &st.other, &st.body].into_iter().flatten().cloned().collect()
    }

    fn walk(&self, ids: &[usize], inside: bool, out: &mut Vec<(usize, bool)>) {
        for &s in ids {
            out.push((s, inside));
            for part in self.children(s) {
                self.walk(&self.lists[part.list], inside || is_loop(self.sts[s].kind), out);
            }
        }
    }
    pub fn walked(&self, ids: &[usize]) -> Vec<(usize, bool)> {
        let mut v = vec![];
        self.walk(ids, false, &mut v);
        v
    }
    pub fn blocks(&self, list: usize, out: &mut Vec<usize>) {
        out.push(list);
        for &s in &self.lists[list] {
            for part in self.children(s) {
                self.blocks(part.list, out);
            }
        }
    }
    pub fn gotos(&self, ids: &[usize], name: Option<&[char]>) -> Vec<(usize, bool)> {
        self.walked(ids)
            .into_iter()
            .filter(|&(s, _)| self.sts[s].kind == "goto" && self.sts[s].target.as_deref() == name)
            .collect()
    }
    pub fn labels(&self, ids: &[usize]) -> Vec<usize> {
        self.walked(ids).into_iter().filter(|&(s, _)| self.sts[s].kind == "label").map(|x| x.0).collect()
    }
    pub fn free_jumps(&self, ids: &[usize]) -> bool {
        self.walked(ids).iter().any(|&(s, lp)| self.sts[s].kind == "jump" && !lp)
    }
    pub fn name(&self, s: usize) -> &[char] {
        self.sts[s].name.as_deref().unwrap_or(&[])
    }
}

fn not_(cond: &[char]) -> Text {
    let c = strip(cond);
    match negate(c) {
        Some(t) if !t.is_empty() => t,
        _ => {
            let mut o = ch("!(");
            o.extend_from_slice(c);
            o.push(')');
            o
        }
    }
}

pub fn indent_of(source: &[char], at: usize) -> Text {
    let line = source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let tail = &source[line..];
    let n = tail.iter().take_while(|&&c| c == ' ' || c == '\t').count();
    tail[..n].to_vec()
}

fn lstrip_ws(t: &[char]) -> &[char] {
    let mut a = 0;
    while a < t.len() && py_isspace(t[a]) {
        a += 1;
    }
    &t[a..]
}

fn label_row(r: &[char]) -> bool {
    re(&format!(r"\s*{IDENT}:\s*$")).match_at(r, 0).is_some()
}

/// `_lines(text, indent)`
fn lines(text: &[char], indent: &[char]) -> Text {
    let mut rows: Vec<Text> = text.split(|&c| c == '\n').map(|x| x.to_vec()).collect();
    while !rows.is_empty() && strip(&rows[0]).is_empty() {
        rows.remove(0);
    }
    while !rows.is_empty() && strip(&rows[rows.len() - 1]).is_empty() {
        rows.pop();
    }
    if rows.is_empty() {
        return vec![];
    }
    rows[0] = lstrip_ws(&rows[0]).to_vec();
    let base = rows[1..]
        .iter()
        .filter(|r| !strip(r).is_empty() && !label_row(r))
        .map(|r| r.len() - lstrip_ws(r).len())
        .min()
        .unwrap_or(0);
    let first = rows[0].clone();
    // CPython shares one-character strings: an equal later row `is` the first row
    let first_is_singleton = first.len() == 1 && (first[0] as u32) < 256;
    let default_re = re(r"\s*default:");
    let mut out: Text = vec![];
    for (idx, r) in rows.iter().enumerate() {
        if label_row(r) && default_re.match_at(r, 0).is_none() {
            out.extend_from_slice(strip(r));
            out.push('\n');
        } else {
            let is_first = idx == 0 || (first_is_singleton && *r == first);
            let t: &[char] = if is_first { lstrip_ws(r) } else { slice_from(r, base) };
            if !strip(r).is_empty() {
                out.extend_from_slice(indent);
                out.extend(ch("    "));
                out.extend_from_slice(rstrip(t));
                out.push('\n');
            } else {
                out.push('\n');
            }
        }
    }
    out
}

fn span(source: &[char], start: usize, end: usize) -> Text {
    let line = source[..start].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let from = if strip(&source[line..start]).is_empty() { line } else { start };
    slice(source, from, end).to_vec()
}

fn replace_gotos(source: &[char], start: usize, end: usize, name: &[char], by: &str) -> Text {
    let pat = re(&format!(r"\bgoto\s+{}\s*;", esc(name)));
    super::csource::sub(&pat, &span(source, start, end), &ch(by))
}

fn cat(parts: &[&[char]]) -> Text {
    let mut o = vec![];
    for p in parts {
        o.extend_from_slice(p);
    }
    o
}

fn line_start_of(source: &[char], at: usize) -> usize {
    source[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1)
}

fn tail_after_nl(t: &[char]) -> &[char] {
    if t.first() == Some(&'\n') { &t[1..] } else { t }
}

fn loop_variants(a: &Arena, source: &[char], function: &[usize], label_list: &[usize], i: usize, name: &[char]) -> Out {
    let label = label_list[i];
    let gotos = a.gotos(function, Some(name));
    let region_idx: Vec<usize> = (i + 1..label_list.len())
        .filter(|&k| {
            gotos.iter().any(|&(g, _)| a.sts[g].start >= a.sts[label_list[k]].start && a.sts[g].end <= a.sts[label_list[k]].end)
        })
        .collect();
    let Some(&j) = region_idx.last() else { return vec![] };
    let region: Vec<usize> = label_list[i + 1..j + 1].to_vec();
    let inside = a.gotos(&region, Some(name));
    if inside.len() != gotos.len() || inside.iter().any(|x| x.1) {
        return vec![];
    }
    if a.free_jumps(&region) || a.walked(&region).iter().any(|&(s, _)| a.sts[s].kind == "case") {
        return vec![];
    }
    for inner in a.labels(&region) {
        let n = a.name(inner);
        if a.gotos(&region, Some(n)).len() != a.gotos(function, Some(n)).len() {
            return vec![];
        }
    }
    let mut indent = indent_of(source, a.sts[label].start);
    if indent.is_empty() && !region.is_empty() {
        indent = indent_of(source, a.sts[region[0]].start);
    }
    let (start, end) = (a.sts[label].start, a.sts[*region.last().unwrap()].end);
    let mut line_start = line_start_of(source, start);
    if !strip(&source[line_start..start]).is_empty() {
        line_start = start;
    }
    let head = &source[..line_start];
    let tail = &source[end..];
    let mut found: Out = vec![];
    let mut emit = |text: Text, found: &mut Out| {
        let rest = tail_after_nl(tail);
        found.push(("goto_backward_loop", cat(&[head, &text, rest])));
    };
    let last = *region.last().unwrap();
    let ls = &a.sts[last];
    let then = if ls.kind == "if" { ls.then.clone() } else { None };
    let cond: Option<Text> = if ls.kind == "if" { ls.cond.map(|(x, y)| strip(&source[x..y]).to_vec()) } else { None };
    let then_ids: Vec<usize> = then.as_ref().map(|t| a.lists[t.list].clone()).unwrap_or_default();
    let simple_tail = ls.kind == "if"
        && ls.other.is_none()
        && !then_ids.is_empty()
        && a.sts[*then_ids.last().unwrap()].kind == "goto"
        && a.sts[*then_ids.last().unwrap()].target.as_deref() == Some(name);
    let prefix: Text = if region.len() > 1 { span(source, a.sts[region[0]].start, ls.start) } else { vec![] };
    let ind = &indent;
    if simple_tail {
        let inner: Vec<usize> = then_ids[..then_ids.len() - 1].to_vec();
        let cnd = cond.clone().unwrap();
        if inner.is_empty() && inside.len() == 1 {
            let t = cat(&[ind, &ch("do {\n"), &lines(&prefix, ind), ind, &ch("} while ("), &cnd, &ch(");\n")]);
            emit(t, &mut found);
        }
        if strip(&prefix).is_empty() && !inner.is_empty() {
            let text = replace_gotos(source, a.sts[inner[0]].start, a.sts[*inner.last().unwrap()].end, name, "continue;");
            let t = cat(&[ind, &ch("while ("), &cnd, &ch(") {\n"), &lines(&text, ind), ind, &ch("}\n")]);
            emit(t, &mut found);
        }
        if !inner.is_empty() || !strip(&prefix).is_empty() {
            let pre = if !strip(&prefix).is_empty() { replace_gotos(source, a.sts[region[0]].start, ls.start, name, "continue;") } else { vec![] };
            let mid = if !inner.is_empty() {
                replace_gotos(source, a.sts[inner[0]].start, a.sts[*inner.last().unwrap()].end, name, "continue;")
            } else {
                vec![]
            };
            let t = cat(&[
                ind,
                &ch("for (;;) {\n"),
                &lines(&pre, ind),
                ind,
                &ch("    if ("),
                &not_(&cnd),
                &ch(") {\n"),
                ind,
                &ch("        break;\n"),
                ind,
                &ch("    }\n"),
                &lines(&mid, ind),
                ind,
                &ch("}\n"),
            ]);
            emit(t, &mut found);
        }
    }
    if ls.kind == "goto" && ls.target.as_deref() == Some(name) && !strip(&prefix).is_empty() {
        let body = replace_gotos(source, a.sts[region[0]].start, ls.start, name, "continue;");
        let t = cat(&[ind, &ch("while (1) {\n"), &lines(rstrip(&body), ind), ind, &ch("}\n")]);
        emit(t, &mut found);
    }
    let generic = replace_gotos(source, a.sts[region[0]].start, ls.end, name, "continue;");
    let t = cat(&[ind, &ch("for (;;) {\n"), &lines(&generic, ind), ind, &ch("    break;\n"), ind, &ch("}\n")]);
    emit(t, &mut found);
    found
}

fn into_later_arm(a: &Arena, source: &[char], stmts: &[usize], i: usize, name: Option<&[char]>) -> Out {
    let s = stmts[i];
    for k in i + 1..stmts.len() {
        let later = stmts[k];
        if a.sts[later].kind != "if" {
            continue;
        }
        for part in [a.sts[later].then.clone(), a.sts[later].other.clone()] {
            let Some(part) = part else { continue };
            if !part.block {
                continue;
            }
            let arm = a.lists[part.list].clone();
            let Some(at) = arm.iter().position(|&x| a.sts[x].kind == "label" && a.sts[x].name.as_deref() == name) else { continue };
            let tail: Vec<usize> = arm[at + 1..].to_vec();
            let middle: Vec<usize> = stmts[i + 1..k].to_vec();
            let mut both = tail.clone();
            both.extend(&middle);
            if tail.is_empty()
                || !a.labels(&tail).is_empty()
                || !a.labels(&middle).is_empty()
                || a.walked(&both).iter().any(|&(x, _)| matches!(a.sts[x].kind, "case" | "goto" | "jump") || is_loop(a.sts[x].kind))
            {
                return vec![];
            }
            let ss = &a.sts[s];
            let indent = indent_of(source, ss.start);
            let (c0, c1) = ss.cond.unwrap();
            let cond = strip(&source[c0..c1]).to_vec();
            let inner: Vec<usize> = a.lists[ss.then.as_ref().unwrap().list][..a.lists[ss.then.as_ref().unwrap().list].len() - 1].to_vec();
            let label = arm[at];
            let mut line = line_start_of(source, a.sts[label].start);
            if !strip(&source[line..a.sts[label].start]).is_empty() {
                line = a.sts[label].start;
            }
            let le = a.sts[label].end;
            let drop_end = le + if source.get(le) == Some(&'\n') { 1 } else { 0 };
            let rest = cat(&[&span(source, a.sts[stmts[i + 1]].start, line), slice(source, drop_end, a.sts[later].end)]);
            let mut then_text: Text = if !inner.is_empty() {
                let mut t = span(source, a.sts[inner[0]].start, a.sts[*inner.last().unwrap()].end);
                t.push('\n');
                t
            } else {
                vec![]
            };
            then_text.extend(span(source, a.sts[tail[0]].start, a.sts[*tail.last().unwrap()].end));
            let out = cat(&[
                &ch("if ("),
                &cond,
                &ch(") {\n"),
                &lines(&then_text, &indent),
                &indent,
                &ch("} else {\n"),
                &lines(&rest, &indent),
                &indent,
                &ch("}"),
            ]);
            return vec![("goto_forward_else", cat(&[&source[..ss.start], &out, &source[a.sts[later].end..]]))];
        }
        return vec![];
    }
    vec![]
}

fn else_variants(a: &Arena, source: &[char], function: &[usize], label_list: &[usize], i: usize) -> Out {
    let s = label_list[i];
    let ss = &a.sts[s];
    if ss.kind != "if" || ss.other.is_some() {
        return vec![];
    }
    let then = ss.then.clone().unwrap();
    let then_ids = a.lists[then.list].clone();
    if !then.block || then_ids.is_empty() || a.sts[*then_ids.last().unwrap()].kind != "goto" {
        return vec![];
    }
    let name = a.sts[*then_ids.last().unwrap()].target.clone();
    let k = (i + 1..label_list.len()).find(|&k| a.sts[label_list[k]].kind == "label" && a.sts[label_list[k]].name == name);
    let shared = a.gotos(function, name.as_deref()).len() != 1;
    // (gotos before the `if` keep the label; one inside the middle would have to leave the new arm)
    if shared && (k.is_none() || then_ids.len() < 2 || a.gotos(function, name.as_deref()).iter().any(|&(g, _)| a.sts[g].start > a.sts[*then_ids.last().unwrap()].start)) {
        return vec![];
    }
    let Some(k) = k else { return into_later_arm(a, source, label_list, i, name.as_deref()) };
    let middle: Vec<usize> = label_list[i + 1..k].to_vec();
    if a.walked(&middle).iter().any(|&(x, _)| matches!(a.sts[x].kind, "case" | "jump")) {
        return vec![];
    }
    let labs = a.labels(&middle);
    if middle.is_empty() || (!labs.is_empty() && labs.iter().any(|&l| a.gotos(&middle, Some(a.name(l))).len() != a.gotos(function, Some(a.name(l))).len())) {
        return vec![];
    }
    let indent = indent_of(source, ss.start);
    let (c0, c1) = ss.cond.unwrap();
    let cond = strip(&source[c0..c1]).to_vec();
    let inner: Vec<usize> = then_ids[..then_ids.len() - 1].to_vec();
    let mid = span(source, a.sts[middle[0]].start, a.sts[*middle.last().unwrap()].end);
    let label = label_list[k];
    let head = &source[..ss.start];
    if shared {
        let text = span(source, a.sts[inner[0]].start, a.sts[*inner.last().unwrap()].end);
        let line = source[..a.sts[label].start].iter().rposition(|&c| c == '\n').map_or(0, |n| n + 1);
        if !strip(&source[line..a.sts[label].start]).is_empty() {
            return vec![];
        }
        let kept = &source[line..];
        // the middle in the then-arm first: the target falls through into it where the other order branches to it
        let lone = &a.sts[inner[0]];
        let other = if inner.len() == 1 && lone.kind == "if" {
            cat(&[&ch("} else "), &source[lone.start..lone.end], &ch("\n")])
        } else {
            cat(&[&ch("} else {\n"), &lines(&text, &indent), &indent, &ch("}\n")])
        };
        let first = cat(&[&ch("if ("), &not_(&cond), &ch(") {\n"), &lines(&mid, &indent), &indent, &other]);
        let second = cat(&[&ch("if ("), &cond, &ch(") {\n"), &lines(&text, &indent), &indent, &ch("} else {\n"), &lines(&mid, &indent), &indent, &ch("}\n")]);
        return vec![("goto_forward_else", cat(&[head, &first, kept])), ("goto_forward_else", cat(&[head, &second, kept]))];
    }
    let tail = tail_after_nl(&source[a.sts[label].end..]);
    let out = if !inner.is_empty() {
        let text = span(source, a.sts[inner[0]].start, a.sts[*inner.last().unwrap()].end);
        cat(&[&ch("if ("), &cond, &ch(") {\n"), &lines(&text, &indent), &indent, &ch("} else {\n"), &lines(&mid, &indent), &indent, &ch("}\n")])
    } else {
        cat(&[&ch("if ("), &not_(&cond), &ch(") {\n"), &lines(&mid, &indent), &indent, &ch("}\n")])
    };
    vec![("goto_forward_else", cat(&[head, &out, tail]))]
}

fn fresh(function_text: &[char], base: &str) -> String {
    let (mut name, mut n) = (base.to_string(), 2);
    while re(&format!(r"\b{name}\b")).search(function_text, 0).is_some() {
        name = format!("{base}{n}");
        n += 1;
    }
    name
}

fn unindent_rows(t: &[char], indent: &[char]) -> Text {
    let mut prefix = indent.to_vec();
    prefix.extend(ch("    "));
    let mut out = vec![];
    for r in splitlines_keep(t) {
        if r.starts_with(&prefix) {
            out.extend_from_slice(&r[4..]);
        } else {
            out.extend_from_slice(r);
        }
    }
    out
}

fn text_of(a: &Arena, source: &[char], seq: &[usize]) -> Text {
    if seq.is_empty() {
        vec![]
    } else {
        span(source, a.sts[seq[0]].start, a.sts[*seq.last().unwrap()].end)
    }
}

fn nested_entry_else(a: &Arena, source: &[char], clean: &[char], function: &[usize], opening: usize, stmts: &[usize], i: usize) -> Out {
    if i + 2 >= stmts.len() {
        return vec![];
    }
    let (assign, test) = (stmts[i], stmts[i + 1]);
    if a.sts[assign].kind != "simple" || a.sts[test].kind != "if" || a.sts[test].other.is_some() {
        return vec![];
    }
    let astxt = strip(&source[a.sts[assign].start..a.sts[assign].end]).to_vec();
    let Some(m) = super::rx(&[&ch(&format!(r"(?:({IDENT})\s*=\s*([^=].*);\s*$)"))], crate::pyre::DOTALL).match_at(&astxt, 0) else { return vec![] };
    if lstrip_ws(group(&astxt, &m, 2)).first() == Some(&'=') {
        return vec![];
    }
    let var = group(&astxt, &m, 1).to_vec();
    let expr = strip(group(&astxt, &m, 2)).to_vec();
    let then_ids = a.lists[a.sts[test].then.as_ref().unwrap().list].clone();
    if then_ids.len() != 1 || a.sts[then_ids[0]].kind != "goto" {
        return vec![];
    }
    let name = a.sts[then_ids[0]].target.clone();
    let (c0, c1) = a.sts[test].cond.unwrap();
    let cond1 = strip(&source[c0..c1]).to_vec();
    let vs = st(&var);
    if re(&format!(r"\b{vs}\b")).search(&cond1, 0).is_none() || a.gotos(function, name.as_deref()).len() != 1 {
        return vec![];
    }
    let Some(k) = (i + 2..stmts.len()).find(|&k| a.sts[stmts[k]].kind == "if") else { return vec![] };
    let middle: Vec<usize> = stmts[i + 2..k].to_vec();
    let nest = stmts[k];
    if middle.iter().any(|&x| a.sts[x].kind != "simple") {
        return vec![];
    }
    let arm = a.sts[nest].then.clone().unwrap();
    let arm_ids = a.lists[arm.list].clone();
    let Some(pos) = arm_ids.iter().position(|&x| a.sts[x].kind == "label" && a.sts[x].name == name) else { return vec![] };
    if !arm.block {
        return vec![];
    }
    let before: Vec<usize> = arm_ids[..pos].to_vec();
    let after: Vec<usize> = arm_ids[pos + 1..].to_vec();
    let inner_e: Vec<usize> = a.sts[nest].other.as_ref().map(|o| a.lists[o.list].clone()).unwrap_or_default();
    let mut all = before.clone();
    all.extend(&after);
    all.extend(&inner_e);
    if after.is_empty() || a.walked(&all).iter().any(|&(x, _)| matches!(a.sts[x].kind, "case" | "jump")) {
        return vec![];
    }
    for (which, part) in [&before, &inner_e].into_iter().enumerate() {
        for lab in a.labels(part) {
            let n = a.name(lab);
            if a.gotos(part, Some(n)).len() != a.gotos(function, Some(n)).len() && which == 0 {
                return vec![];
            }
        }
    }
    let region = slice_from(clean, opening);
    let Some(decl) = re_m(&format!(r"^[ \t]*((?:[A-Za-z_]\w*[ \t]+)+\**)[ \t]*{vs}\s*;")).search(region, 0) else { return vec![] };
    let ctype = strip(group(region, &decl, 1)).to_vec();
    let indent = indent_of(source, a.sts[test].start);
    let tmp = fresh(region, "entry_tmp");
    let cond1_t = super::csource::sub(&re(&format!(r"\b{vs}\b")), &cond1, &ch(&tmp));
    let (n0, n1) = a.sts[nest].cond.unwrap();
    let cond2 = strip(&source[n0..n1]).to_vec();
    let done = fresh(region, "nested_done");
    let mut entry: Option<String> = if !inner_e.is_empty() && a.sts[inner_e[0]].kind == "label" { Some(st(a.name(inner_e[0]))) } else { None };
    if !inner_e.is_empty() && entry.is_none() {
        entry = Some(fresh(region, "nested_else"));
    }
    let last = *after.last().unwrap();
    let ltxt = &source[a.sts[last].start..a.sts[last].end];
    let terminal = matches!(a.sts[last].kind, "goto" | "jump") || (a.sts[last].kind == "simple" && re(r"return\b").match_at(ltxt, 0).is_some());
    let ind = &indent;
    let skip_to = entry.clone().unwrap_or_else(|| done.clone());
    let mut body = lines(&text_of(a, source, &middle), ind);
    body.extend(cat(&[ind, &ch("    if ("), &not_(&cond2), &ch(&format!(") {{\n")), ind, &ch(&format!("        goto {skip_to};\n")), ind, &ch("    }\n")]));
    body.extend(lines(&text_of(a, source, &before), ind));
    let mut out = cat(&[ind, &ch(&tmp), &ch(" = "), &expr, &ch(";\n"), ind, &ch("if ("), &not_(&cond1_t), &ch(") {\n"), &body, ind, &ch("} else {\n"), ind, &ch("    "), &var, &ch(&format!(" = {tmp};\n")), ind, &ch("}\n")]);
    out.extend(unindent_rows(&lines(&text_of(a, source, &after), ind), ind));
    let need_done = !terminal;
    if !inner_e.is_empty() {
        if need_done {
            out.extend(cat(&[ind, &ch(&format!("goto {done};\n"))]));
        }
        if a.sts[inner_e[0]].kind != "label" {
            out.extend(ch(&format!("{}:\n", entry.clone().unwrap())));
        }
        out.extend(unindent_rows(&lines(&text_of(a, source, &inner_e), ind), ind));
        if need_done {
            out.extend(ch(&format!("{done}: ;\n")));
        }
    } else {
        out.extend(ch(&format!("{done}: ;\n")));
    }
    let astart = a.sts[assign].start;
    let mut head = source[..astart].to_vec();
    let line = line_start_of(source, astart);
    if strip(&source[line..astart]).is_empty() {
        head = source[..line].to_vec();
    }
    let tail = tail_after_nl(&source[a.sts[nest].end..]);
    let mut result = cat(&[&head, &out, tail]);
    let brace = opening + 1;
    let cut = ind.len().saturating_sub(4);
    let pad: Text = if cut == 0 { ch("  ") } else { ind[..cut].to_vec() };
    let ins = cat(&[&ch("\n"), &pad, &ctype, &ch(" "), &ch(&tmp), &ch(";")]);
    let mut r2 = result[..brace.min(result.len())].to_vec();
    r2.extend(ins);
    r2.extend_from_slice(slice_from(&result, brace));
    result = r2;
    vec![(NESTED_ENTRY_FAMILY, result)]
}

#[derive(Clone, Copy)]
pub struct TI {
    pub list: usize,
    pub idx: usize,
    pub owner: Option<usize>,
}

pub fn paths(a: &Arena, list: usize, trail: &[TI], out: &mut Vec<(usize, Vec<TI>)>) {
    for (k, &s) in a.lists[list].iter().enumerate() {
        let mut here = trail.to_vec();
        here.push(TI { list, idx: k, owner: None });
        out.push((s, here.clone()));
        for part in a.children(s) {
            let mut next = here[..here.len() - 1].to_vec();
            next.push(TI { list, idx: k, owner: Some(s) });
            paths(a, part.list, &next, out);
        }
    }
}

fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

pub fn continuation(a: &Arena, source: &[char], trail: &[TI]) -> Vec<Text> {
    let mut rest: Vec<Text> = vec![];
    for depth in (0..trail.len()).rev() {
        let ti = trail[depth];
        for &s in a.lists[ti.list].iter().skip(ti.idx + 1) {
            rest.push(collapse(&source[a.sts[s].start..a.sts[s].end]));
        }
        let owner = if depth > 0 { trail[depth - 1].owner } else { None };
        if let Some(o) = owner {
            if is_loop(a.sts[o].kind) {
                rest.push(ch(&format!("<{} at {}>", a.sts[o].kind, a.sts[o].start)));
                break;
            }
        }
    }
    rest
}

fn breakable(a: &Arena, trail: &[TI]) -> Option<usize> {
    for ti in trail.iter().rev() {
        if let Some(o) = ti.owner {
            if is_loop(a.sts[o].kind) {
                return Some(o);
            }
        }
    }
    None
}

fn case_exit(a: &Arena, source: &[char], trail: &[TI], tail: &[usize]) -> Option<(usize, Text, Text)> {
    let sw = breakable(a, trail)?;
    if a.sts[sw].kind != "switch" || tail.len() != 1 || a.sts[tail[0]].kind != "simple" {
        return None;
    }
    let store = strip(&blank(&source[a.sts[tail[0]].start..a.sts[tail[0]].end])).to_vec();
    fullmatch(&format!(r"(?:{IDENT}|\([^;]+\))\s*=(?!=)\s*[^;]+;"), &store)?;
    let mut t2 = trail[..trail.len() - 1].to_vec();
    let l = trail[trail.len() - 1];
    t2.push(TI { list: l.list, idx: l.idx + 1, owner: None });
    let after = continuation(a, source, &t2);
    let exit = after.first()?;
    // A break directly after the enclosing arms exits the same switch. The
    // caller proves each copy reaches that switch without encountering a loop.
    if fullmatch(r"break\s*;", exit).is_none() && fullmatch(&format!(r"goto\s+{IDENT}\s*;"), exit).is_none() {
        return None;
    }
    Some((sw, store, exit.clone()))
}

fn case_scope_allows_copy(a: &Arena, source: &[char], trail: &[TI], switch: usize, store: &[char]) -> bool {
    let names: BTreeSet<Text> = re(IDENT).find_all(store).iter().map(|m| store[m[0].unwrap()..m[1].unwrap()].to_vec()).collect();
    let decl = re(&format!(r"\s*{IDENT}(?:\s+|\s*\*\s*){IDENT}"));
    let may_shadow = |s: usize| -> bool {
        let text = blank(&source[a.sts[s].start..a.sts[s].end]);
        decl.match_at(&text, 0).is_some() && re(IDENT).find_all(&text).iter().any(|m| names.contains(&text[m[0].unwrap()..m[1].unwrap()].to_vec()))
    };
    for depth in (1..trail.len()).rev() {
        let ti = trail[depth];
        if a.lists[ti.list][..ti.idx].iter().any(|&s| a.sts[s].kind == "simple" && may_shadow(s)) {
            return false;
        }
        if trail[depth - 1].owner == Some(switch) {
            return true;
        }
    }
    false
}

fn starts_with_word(t: &[char], w: &str) -> bool {
    lstrip_ws(t).starts_with(&ch(w))
}

fn tail_variants(a: &Arena, source: &[char], function: &[usize], root: usize) -> Out {
    let mut found: Out = vec![];
    let mut all = vec![];
    paths(a, root, &[], &mut all);
    let trails: HashMap<usize, Vec<TI>> = all.iter().cloned().collect();
    for (label, trail) in &all {
        if a.sts[*label].kind != "label" {
            continue;
        }
        let last = trail[trail.len() - 1];
        let stmts = &a.lists[last.list];
        let mut tail: Vec<usize> = stmts[last.idx + 1..].to_vec();
        let cut = (0..tail.len()).find(|&n| {
            let s = &a.sts[tail[n]];
            let txt = &source[s.start..s.end];
            ((s.kind == "jump" && starts_with_word(txt, "break")) || (s.kind == "simple" && re(r"return\b").match_at(lstrip_ws(txt), 0).is_some()))
                && (n + 1 == tail.len() || a.sts[tail[n + 1]].kind == "case")
        });
        let br = breakable(a, trail);
        if let (Some(c), Some(b)) = (cut, br) {
            if a.sts[b].kind == "switch" {
                tail.truncate(c + 1);
            }
        }
        let lname = a.sts[*label].name.clone();
        let gotos = a.gotos(function, lname.as_deref());
        let mut ce = case_exit(a, source, trail, &tail);
        if let Some((sw, store, jump)) = ce.clone() {
            let mut sites: Vec<&Vec<TI>> = vec![trail];
            for (g, _) in &gotos {
                sites.push(&trails[g]);
            }
            let jtxt = {
                let j = if jump.len() >= 4 { &jump[4..] } else { &[][..] };
                let mut s = strip(j).to_vec();
                if s.last() == Some(&';') {
                    s.pop();
                }
                strip(&s).to_vec()
            };
            let unparsed_break_predecessor = fullmatch(r"break\s*;", &jump).is_some() && lname.as_ref().is_some_and(|label| {
                let code = blank(source);
                let first = a.sts[function[0]].start;
                let last = a.sts[*function.last().unwrap()].end;
                re(&format!(r"\bgoto\s+{}\s*;", esc(label))).find_all(&code[first..last]).len() != gotos.len()
            });
            if Some(&jtxt) == lname.as_ref()
                || unparsed_break_predecessor
                || sites.iter().any(|site| breakable(a, site) != Some(sw) || !case_scope_allows_copy(a, source, site, sw, &store))
            {
                ce = None;
            }
        }
        let breaks = !tail.is_empty() && a.sts[*tail.last().unwrap()].kind == "jump" && starts_with_word(&source[a.sts[*tail.last().unwrap()].start..a.sts[*tail.last().unwrap()].end], "break");
        let body: Vec<usize> = if breaks { tail[..tail.len() - 1].to_vec() } else { tail.clone() };
        if tail.is_empty()
            || gotos.is_empty()
            || !a.labels(&tail).is_empty()
            || a.walked(&body).iter().any(|&(s, _)| matches!(a.sts[s].kind, "case" | "goto" | "jump") || is_loop(a.sts[s].kind))
        {
            continue;
        }
        if breaks && gotos.iter().any(|(g, _)| breakable(a, &trails[g]) != breakable(a, trail)) {
            continue;
        }
        let tl = *tail.last().unwrap();
        let ends = ce.is_some() || breaks || (a.sts[tl].kind == "simple" && re(r"return\b").match_at(&source[a.sts[tl].start..a.sts[tl].end], 0).is_some());
        let mut t2 = trail[..trail.len() - 1].to_vec();
        t2.push(TI { list: last.list, idx: stmts.len() - 1, owner: None });
        let after_tail = continuation(a, source, &t2);
        if !ends && gotos.iter().any(|(g, _)| continuation(a, source, &trails[g]) != after_tail) {
            continue;
        }
        let text = span(source, a.sts[tail[0]].start, a.sts[tl].end);
        let lstart = a.sts[*label].start;
        let mut line = line_start_of(source, lstart);
        if !strip(&source[line..lstart]).is_empty() {
            line = lstart;
        }
        let le = a.sts[*label].end;
        let drop_end = le + if source.get(le) == Some(&'\n') { 1 } else { 0 };
        let mut edits: Vec<(usize, usize, Text)> = vec![(line, drop_end, vec![])];
        for (g, _) in &gotos {
            let gs = &a.sts[*g];
            let indent = indent_of(source, gs.start);
            let copy = lines(&text, if indent.len() >= 4 { &indent[..indent.len() - 4] } else { &[][..] });
            let mut s = 0;
            let mut e = copy.len();
            while s < e && copy[s] == '\n' {
                s += 1;
            }
            while e > s && copy[e - 1] == '\n' {
                e -= 1;
            }
            let mut replacement = lstrip_ws(&copy[s..e]).to_vec();
            if let Some((_, _, jump)) = &ce {
                replacement = cat(&[&ch("{ "), &replacement, &ch(" "), jump, &ch(" }")]);
            }
            edits.push((gs.start, gs.end, replacement));
        }
        edits.sort_by(|x, y| y.cmp(x));
        let mut out = source.to_vec();
        for (s, e, rep) in edits {
            out = cat(&[&out[..s.min(out.len())], &rep, slice_from(&out, e)]);
        }
        found.push(("goto_shared_tail", out));
    }
    found
}

fn tail_at_jump(a: &Arena, source: &[char], clean: &[char], root: usize, function: &[usize]) -> Out {
    if re_m(r"^\s*#|\b(?:__LINE__|__COUNTER__|setjmp|longjmp|asm|__asm__)\b").search(clean, 0).is_some() {
        return vec![];
    }
    let mut all = vec![];
    paths(a, root, &[], &mut all);
    let sites: HashMap<usize, Vec<TI>> = all.iter().cloned().collect();
    let mut results: Out = vec![];
    let casedecl = re(&format!(r"\s*{IDENT}(?:\s+|\s*\*\s*){IDENT}"));
    for (label, trail) in &all {
        let Some(switch) = breakable(a, trail) else { continue };
        if a.sts[*label].kind != "label" || a.sts[switch].kind != "switch" {
            continue;
        }
        let name = a.sts[*label].name.clone().unwrap();
        if re(&format!(r"&&\s*{}\b", esc(&name))).search(clean, 0).is_some() {
            continue;
        }
        let gotos = a.gotos(function, Some(&name));
        if gotos.len() != 1 {
            continue;
        }
        let jump = gotos[0].0;
        let origin = &sites[&jump];
        let ol = origin[origin.len() - 1];
        let owner = if origin.len() >= 2 { origin[origin.len() - 2].owner } else { None };
        let Some(owner) = owner else { continue };
        let owns = a.children(owner).iter().any(|p| p.block && p.list == ol.list);
        if a.sts[jump].start >= a.sts[*label].start
            || a.sts[owner].kind != "if"
            || ol.idx + 1 != a.lists[ol.list].len()
            || breakable(a, origin) != Some(switch)
            || !owns
        {
            continue;
        }
        let last = trail[trail.len() - 1];
        let tail: Vec<usize> = a.lists[last.list][last.idx + 1..].to_vec();
        if !(2..=16).contains(&tail.len())
            || tail.iter().any(|&s| {
                let t = slice(clean, a.sts[s].start, a.sts[s].end);
                a.sts[s].kind != "simple" || casedecl.match_at(t, 0).is_some() || re(r"\s*return\b").match_at(t, 0).is_some()
            })
        {
            continue;
        }
        let tl = *tail.last().unwrap();
        let following = continuation(a, source, &sites[&tl]);
        if following.is_empty() || fullmatch(&format!(r"goto\s+{IDENT}\s*;"), &following[0]).is_none() {
            continue;
        }
        let raw = span(source, a.sts[tail[0]].start, a.sts[tl].end);
        if !(case_scope_allows_copy(a, source, origin, switch, &raw) && case_scope_allows_copy(a, source, trail, switch, &raw)) {
            continue;
        }
        let blocked = origin[1..].iter().any(|ti| {
            a.lists[ti.list][..ti.idx].iter().any(|&s| {
                a.sts[s].kind == "simple" && casedecl.match_at(slice(clean, a.sts[s].start, a.sts[s].end), 0).is_some() && ti.owner != Some(switch)
            })
        });
        if blocked {
            continue;
        }
        let indent = indent_of(source, a.sts[jump].start);
        let moved = rstrip(&lines(&raw, if indent.len() >= 4 { &indent[..indent.len() - 4] } else { &[][..] })).to_vec();
        let at_jump = cat(&[&name, &ch(":\n"), &moved, &ch("\n"), &indent, &following[0]]);
        let old_entry = cat(&[&ch("goto "), &name, &ch(";")]);
        let text = cat(&[&source[..a.sts[jump].start], &at_jump, slice(source, a.sts[jump].end, a.sts[*label].start), &old_entry, &source[a.sts[tl].end..]]);
        results.push((RELOCATE_FAMILY, text));
    }
    results.truncate(3);
    results
}

/// `variants(source, name)`: `[(family, text)]`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(span_) = find(source, name) else { return vec![] };
    let clean = blank(source);
    let Some(opening) = (span_.0..span_.1.min(clean.len())).find(|&i| clean[i] == '{') else { return vec![] };
    let Some(end) = close(&clean, opening, '{', '}').filter(|&e| e != 0) else { return vec![] };
    if find_text(slice(&clean, opening, end), &ch("goto"), 0).is_none() {
        return vec![];
    }
    let mut a = Arena { sts: vec![], lists: vec![] };
    let Ok(root) = a.parse(&clean, opening + 1, end - 1) else { return vec![] };
    let function = a.lists[root].clone();
    let mut result = tail_at_jump(&a, source, &clean, root, &function);
    let mut order = vec![];
    a.blocks(root, &mut order);
    for lid in order {
        let stmts = a.lists[lid].clone();
        for (i, &s) in stmts.iter().enumerate() {
            match a.sts[s].kind {
                "label" => result.extend(loop_variants(&a, source, &function, &stmts, i, &a.sts[s].name.clone().unwrap())),
                "if" => result.extend(else_variants(&a, source, &function, &stmts, i)),
                "simple" => result.extend(nested_entry_else(&a, source, &clean, &function, opening, &stmts, i)),
                _ => {}
            }
        }
    }
    result.extend(tail_variants(&a, source, &function, root));
    let mut seen: Vec<Text> = vec![];
    let mut out: Vec<(Text, Text)> = vec![];
    for (family, text) in result {
        if !seen.contains(&text) && text != source {
            seen.push(text.clone());
            out.push((ch(family), text));
        }
    }
    out.truncate(8);
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_structure_repairs.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_earlier_gotos_share_is_kept_after_the_if_and_its_else() {
        let source = "void f(int t) {\n    if (a) {\n        goto skip;\n    }\n    if (t != 2) {\n        if (t == 3) {\n            return;\n        }\n        goto skip;\n    }\n    one();\n    two();\nskip:\n    p += 8;\n}\n";
        let children = |source: &str| -> Vec<String> {
            variants(&ch(source), &ch("f")).into_iter().filter(|(f, t)| *f == ch("goto_forward_else") && !t.iter().collect::<String>().contains("t != 2) {\n        if (t == 3) {\n            return;\n        }\n        goto")).map(|(_, t)| t.iter().collect()).collect()
        };
        let out = children(source);
        assert!(out.iter().any(|c| c.contains("    if (t == 2) {\n") && c.contains("    } else if (t == 3) {\n") && c.contains("}\nskip:\n    p += 8;") && c.contains("goto skip;")), "{out:?}");
        assert!(out.iter().any(|c| c.contains("    if (t != 2) {\n") && c.contains("    } else {\n") && c.contains("}\nskip:\n")), "{out:?}");
        // a goto to the label from the statements between would leave the new arm
        assert!(!children(&source.replace("one();", "if (b) { goto skip; }")).iter().any(|c| c.contains("} else if (t == 3)")));
    }

    #[test]
    fn moves_shared_store_into_same_switch_breaks() {
        let source = ch("void f(int mode, int flag) {
  switch (mode) {
    case 0:
      if (flag == 1) {
        start_one();
        goto done;
      }
      if (flag == 2) {
        start_two();
        goto done;
      }
      if (flag == 3) {
        start_three();
      done:
        state = 5;
      }
      break;
  }
}");
        let variants = variants(&source, &ch("f"));
        let child = variants.iter().find(|(family, _)| *family == ch("goto_shared_tail")).expect("shared exit child");
        let code: String = child.1.iter().collect();
        assert_eq!(code.matches("state = 5;").count(), 3);
        assert_eq!(code.matches("state = 5; break;").count(), 2);
        assert!(!code.contains("goto done"));
    }

    #[test]
    fn keeps_label_with_predecessor_inside_unparsed_labeled_if_arm() {
        let source = ch("void f(int mode, int flag) {
  switch (mode) {
    case 0:
      if (flag <= 2) {
        if (flag == 1) goto start;
        if (flag == 2) start: {
          first();
        } else {
          second();
        }
        goto done;
      }
      if (flag == 3) {
        third();
        goto done;
      }
      if (flag == 4) {
      done:
        state = 5;
      }
      break;
  }
}");
        assert!(!variants(&source, &ch("f")).iter().any(|(family, _)| *family == ch("goto_shared_tail")));
    }

    #[test]
    fn does_not_copy_switch_exit_into_loop() {
        let source = ch("void f(int mode, int flag) {
  switch (mode) {
    case 0:
      while (flag > 10) {
        start_one();
        goto done;
      }
      if (flag == 3) {
        start_three();
      done:
        state = 5;
      }
      break;
  }
}");
        assert!(!variants(&source, &ch("f")).iter().any(|(family, _)| *family == ch("goto_shared_tail")));
    }
}
