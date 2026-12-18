//! local_flow.py: bounded control-flow liveness for unescaped scalar matching locals (a hub: ~80 modules call `analyze`).
//!
//! Public API for later ports (Python names kept):
//! * [`analyze`]`(source, name, declarations, allow_unrelated_volatile) -> Option<Flow>`: `None` is the Python's "no advice"
//!   (no function, `asm`/`setjmp`, volatile, unsupported syntax). Pass `None` for `declarations` to analyse every
//!   [`locals_for`](super::integer_repair_support::locals_for) local, or `Some(&decls)` with `Decl`s taken from it.
//!   [`analyze_checked`] also reports nesting deeper than [`MAX_DEPTH`] as `Err(TooDeep)`: the Python may still answer there
//!   (its recursion limit is about 300 levels), so a differential harness keeps the Python for it.
//! * [`Flow`]: `part` (the `View`), `locals`, `names`, `nodes` (index = node id), `labels` (insertion order), `gotos`,
//!   `entry`; methods `at`, `dead`, `shape`, `reachability`. A clone is independent (`Flow::clone`), as `Flow.clone()` is.
//! * [`Node`]: `start`/`end` (offsets into `part.clean`), `uses`, `defines`, `successors`, `live` (sets; `BTreeSet`).
//! * [`disjoint`], [`hints`] as in the Python.
//! The Python's `analyze` cache and the flow's memo are not ported: a Rust caller that wants one keeps its own `Flow` and
//! clones it. `MAX_NODES`/`MAX_LOCALS` are the Python limits. Only ASCII digits are read by `hints`' `_\d+$` trimming.
use super::integer_repair_support::{locals_for, refs, view, Decl, View, IDENT};
use super::pattern_repairs::{close, rstrip};
use super::{cs, escape, rx};
use crate::pyre::{Regex, DOTALL};
use crate::scan::py_isspace;
use std::collections::{BTreeMap, BTreeSet};

type Text = Vec<char>;

/// `MAX_NODES`.
pub const MAX_NODES: usize = 2048;
/// `MAX_LOCALS`.
pub const MAX_LOCALS: usize = 256;
/// Nesting of statements beyond which [`analyze_checked`] says `TooDeep` (the Python's recursion limit is its own).
pub const MAX_DEPTH: usize = 200;

/// `Node`: one statement or condition: its span in `part.clean`, the locals it reads (`uses`) and plainly assigns
/// (`defines`), its `successors` (node indexes) and the locals live on entry (`live`).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Node {
    pub start: usize,
    pub end: usize,
    pub uses: BTreeSet<Text>,
    pub defines: BTreeSet<Text>,
    pub successors: BTreeSet<usize>,
    pub live: BTreeSet<Text>,
}

/// The flow could not be decided in Rust because the nesting is deeper than [`MAX_DEPTH`].
#[derive(Debug, PartialEq, Eq)]
pub struct TooDeep;

enum Fail {
    Value,
    Deep,
}

type R<T> = Result<T, Fail>;

/// `Flow`: the control-flow graph and liveness of one function's scalar locals.
#[derive(Clone)]
pub struct Flow {
    pub part: View,
    pub locals: Vec<Decl>,
    pub names: BTreeSet<Text>,
    pub nodes: Vec<Node>,
    /// `labels` in insertion order (label name, node index).
    pub labels: Vec<(Text, usize)>,
    /// `gotos` as recorded (node index, label name).
    pub gotos: Vec<(usize, Text)>,
    pub entry: Option<usize>,
    depth: usize,
    cases: Vec<Vec<(usize, bool)>>,
    pats: Pats,
}

#[derive(Clone)]
struct Pats {
    ident: Regex,
    ident_start: Regex,
    assign: Regex,
    record: Regex,
    keyword: Regex,
    while_open: Regex,
    label_end: Regex,
    label_full: Regex,
    decl_end: Regex,
    else_: Regex,
    case_: Regex,
    goto_: Regex,
}

impl Pats {
    fn new() -> Pats {
        let r = |p: &str, f: u32| rx(&[&cs(p)], f);
        Pats {
            ident: r(&format!(r"\b{IDENT}\b"), 0),
            ident_start: r(IDENT, 0),
            assign: r(&format!(r"\s*({IDENT})\s*=(?!=)(.*?);?\s*\Z"), DOTALL),
            record: r(&format!(r"(?:(typedef)\s+)?(?:struct|union)(?:\s+{IDENT})?\s*{{"), 0),
            keyword: r(r"(if|while|for|switch|do)\b", 0),
            while_open: r(r"\s*while\s*\(", 0),
            label_end: r(&format!(r"(?:case\s+[^:;{{}}]+|default|{IDENT})\s*:(?!:)"), 0),
            label_full: r(&format!(r"\s*(case\s+[^:;{{}}]+|default|{IDENT})\s*:\s*\Z"), 0),
            decl_end: r(&format!(r"\s*(?:{IDENT}\s*)?;"), 0),
            else_: r(r"else\b", 0),
            case_: r(r"case\b", 0),
            goto_: r(&format!(r"goto\s+({IDENT})\s*;\Z"), 0),
        }
    }
}

fn ident_after(text: &[char], p: &Regex) -> Option<Text> {
    p.match_at(text, 0).map(|m| text[m[0].unwrap()..m[1].unwrap()].to_vec())
}

/// `re.search(r'(?:\.|->)\s*$', prefix)`: the text ends in a member access operator (past any whitespace).
fn member_before(prefix: &[char]) -> bool {
    let t = rstrip(prefix);
    t.last() == Some(&'.') || (t.len() >= 2 && t[t.len() - 2..] == ['-', '>'])
}

impl Flow {
    /// `Flow(part, declarations)`; `Err` where the Python raises `ValueError`.
    fn new(part: View, declarations: Option<&[Decl]>) -> R<Flow> {
        let pats = Pats::new();
        let body: Text = part.body().to_vec();
        let all: Vec<Decl> = match declarations {
            None => locals_for(&part),
            Some(d) => d.to_vec(),
        };
        let mut locals = vec![];
        for decl in all {
            let n: String = decl.name(&part).iter().collect();
            let taken = rx(&[&cs(&format!(r"(?&)\s*(?:\(\s*)*{}\b", escape(&cs(&n)).iter().collect::<String>()))], 0)
                .search(&body, 0)
                .is_some();
            if !taken {
                locals.push(decl);
            }
        }
        if locals.len() > MAX_LOCALS {
            return Err(Fail::Value);
        }
        let names = locals.iter().map(|d| d.name(&part).to_vec()).collect();
        let mut flow = Flow {
            part,
            locals,
            names,
            nodes: vec![],
            labels: vec![],
            gotos: vec![],
            entry: None,
            depth: 0,
            cases: vec![],
            pats,
        };
        let end = close(&flow.part.clean, flow.part.opening, '{', '}').ok_or(Fail::Value)?;
        flow.entry = flow.sequence(flow.part.opening + 1, end - 1, None, None, None, None)?;
        let gotos = flow.gotos.clone();
        for (index, label) in gotos {
            let target = flow.labels.iter().find(|(l, _)| *l == label).ok_or(Fail::Value)?.1;
            flow.nodes[index].successors.insert(target);
        }
        let mut changed = true;
        while changed {
            changed = false;
            for k in (0..flow.nodes.len()).rev() {
                let mut outgoing: BTreeSet<Text> = BTreeSet::new();
                for &n in &flow.nodes[k].successors {
                    outgoing.extend(flow.nodes[n].live.iter().cloned());
                }
                let node = &flow.nodes[k];
                let mut live = node.uses.clone();
                live.extend(outgoing.difference(&node.defines).cloned());
                if live != node.live {
                    flow.nodes[k].live = live;
                    changed = true;
                }
            }
        }
        Ok(flow)
    }

    /// `Flow(part, declarations)` for a caller's own `Decl`s: `Ok(None)` where the Python raises `ValueError`, `Err(TooDeep)` where
    /// the nesting is beyond [`MAX_DEPTH`] (the Python may raise `RecursionError` or answer).
    pub fn build(part: View, declarations: &[Decl]) -> Result<Option<Flow>, TooDeep> {
        match Flow::new(part, Some(declarations)) {
            Ok(f) => Ok(Some(f)),
            Err(Fail::Value) => Ok(None),
            Err(Fail::Deep) => Err(TooDeep),
        }
    }

    /// `Flow.statement_end(pos, end)`: `Ok(None)` where the Python raises `ValueError`.
    pub fn statement_end_at(&mut self, pos: usize, end: usize) -> Result<Option<usize>, TooDeep> {
        match self.statement_end(pos, end) {
            Ok(v) => Ok(Some(v)),
            Err(Fail::Value) => Ok(None),
            Err(Fail::Deep) => Err(TooDeep),
        }
    }

    /// `Flow.shape()`: the entry and each node's sorted successors.
    pub fn shape(&self) -> (Option<usize>, Vec<Vec<usize>>) {
        (self.entry, self.nodes.iter().map(|n| n.successors.iter().copied().collect()).collect())
    }

    /// `Flow.reachability()`: (blocks reachable from the entry in reverse postorder, their predecessors in node order
    /// of discovery). Not memoised here.
    pub fn reachability(&self) -> (Vec<usize>, BTreeMap<usize, Vec<usize>>) {
        let mut order: Vec<usize> = vec![];
        let mut seen: BTreeSet<usize> = BTreeSet::new();
        if let Some(entry) = self.entry {
            seen.insert(entry);
            let mut stack: Vec<(usize, Vec<usize>, usize)> =
                vec![(entry, self.nodes[entry].successors.iter().copied().collect(), 0)];
            while let Some(top) = stack.last_mut() {
                let (index, children, at) = (top.0, &top.1, &mut top.2);
                let mut pushed = None;
                while *at < children.len() {
                    let child = children[*at];
                    *at += 1;
                    if !seen.contains(&child) {
                        seen.insert(child);
                        pushed = Some(child);
                        break;
                    }
                }
                match pushed {
                    Some(child) => stack.push((child, self.nodes[child].successors.iter().copied().collect(), 0)),
                    None => {
                        order.push(index);
                        stack.pop();
                    }
                }
            }
            order.reverse();
        }
        let mut predecessors: BTreeMap<usize, Vec<usize>> = order.iter().map(|&i| (i, vec![])).collect();
        for &index in &order {
            for &child in &self.nodes[index].successors {
                predecessors.get_mut(&child).unwrap().push(index);
            }
        }
        (order, predecessors)
    }

    /// `Flow.node(start, end, successors)`: a statement node; only a plain scalar assignment kills an incoming value.
    fn node(&mut self, start: usize, end: usize, successors: &[Option<usize>]) -> R<usize> {
        if self.nodes.len() >= MAX_NODES {
            return Err(Fail::Value);
        }
        let text: Text = super::pattern_repairs::slice(&self.part.clean, start, end).to_vec();
        let mut uses: BTreeSet<Text> = BTreeSet::new();
        for m in self.pats.ident.find_all(&text) {
            let (s, e) = (m[0].unwrap(), m[1].unwrap());
            let word = &text[s..e];
            if self.names.contains(word) && !member_before(&text[..s]) {
                uses.insert(word.to_vec());
            }
        }
        let mut defines: BTreeSet<Text> = BTreeSet::new();
        if let Some(m) = self.pats.assign.match_at(&text, 0) {
            let target = text[m[2].unwrap()..m[3].unwrap()].to_vec();
            if self.names.contains(&target) {
                let rest = &text[m[4].unwrap()..m[5].unwrap()];
                defines.insert(target.clone());
                let read = self
                    .pats
                    .ident
                    .find_all(rest)
                    .iter()
                    .any(|h| rest[h[0].unwrap()..h[1].unwrap()] == target[..] && !member_before(&rest[..h[0].unwrap()]));
                if !read {
                    uses.remove(&target);
                }
            }
        }
        for decl in &self.locals {
            if start <= decl.start && decl.end <= end {
                let n = decl.name(&self.part).to_vec();
                uses.remove(&n);
                defines.insert(n);
            }
        }
        let index = self.nodes.len();
        let successors = successors.iter().flatten().copied().collect();
        self.nodes.push(Node { start, end, uses, defines, successors, live: BTreeSet::new() });
        Ok(index)
    }

    /// `Flow.skip(pos, end)`.
    pub fn skip(&self, mut pos: usize, end: usize) -> usize {
        while pos < end && py_isspace(self.part.clean[pos]) {
            pos += 1;
        }
        pos
    }

    /// `Flow.condition(pos)`: the span of the next parenthesised condition, `(opening, just past the closing bracket)`.
    fn condition(&self, pos: usize) -> R<(usize, usize)> {
        let text = &self.part.clean;
        let start = text.iter().skip(pos).position(|&c| c == '(').map(|p| p + pos).ok_or(Fail::Value)?;
        let end = close(text, start, '(', ')').ok_or(Fail::Value)?;
        Ok((start, end))
    }

    fn enter(&mut self) -> R<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Fail::Deep);
        }
        Ok(())
    }

    /// `Flow.statement_end(pos, end)`: complete statement boundaries, not mistaking call/loop semicolons for ends.
    fn statement_end(&mut self, pos: usize, end: usize) -> R<usize> {
        self.enter()?;
        let r = self.statement_end_inner(pos, end);
        self.depth -= 1;
        r
    }

    fn statement_end_inner(&mut self, pos: usize, end: usize) -> R<usize> {
        let text = self.part.clean.clone();
        let text = &text[..];
        if text.get(pos) == Some(&'{') {
            return close(text, pos, '{', '}').ok_or(Fail::Value);
        }
        if let Some(record) = self.pats.record.match_at(text, pos) {
            let closing = close(text, record[1].unwrap() - 1, '{', '}');
            let declaration = closing.and_then(|c| self.pats.decl_end.match_at(text, c));
            let declaration = declaration.ok_or(Fail::Value)?;
            let (ds, de) = (declaration[0].unwrap(), declaration[1].unwrap());
            if record[2].is_some() && !has_ident(&text[ds..de]) {
                return Err(Fail::Value);
            }
            return Ok(de);
        }
        if let Some(k) = self.pats.keyword.match_at(text, pos) {
            let kind: String = text[k[2].unwrap()..k[3].unwrap()].iter().collect();
            if kind == "do" {
                let b = self.skip(pos + 2, end);
                let body_end = self.statement_end(b, end)?;
                if self.pats.while_open.match_at(text, body_end).is_none() {
                    return Err(Fail::Value);
                }
                let (_, stop) = self.condition(body_end)?;
                let stop = self.skip(stop, end);
                if text.get(stop) != Some(&';') {
                    return Err(Fail::Value);
                }
                return Ok(stop + 1);
            }
            let (_, cond_end) = self.condition(pos + kind.len())?;
            let b = self.skip(cond_end, end);
            let mut stop = self.statement_end(b, end)?;
            if stop >= 1 && text.get(stop - 1) == Some(&':') {
                return Err(Fail::Value);
            }
            if kind == "if" {
                let other = self.skip(stop, end);
                if self.pats.else_.match_at(text, other).is_some() {
                    let b = self.skip(other + 4, end);
                    stop = self.statement_end(b, end)?;
                    if stop >= 1 && text.get(stop - 1) == Some(&':') {
                        return Err(Fail::Value);
                    }
                }
            }
            return Ok(stop);
        }
        if let Some(l) = self.pats.label_end.match_at(text, pos) {
            return Ok(l[1].unwrap());
        }
        let mut cursor = pos;
        while cursor < end {
            let c = text[cursor];
            if c == '(' || c == '[' {
                cursor = close(text, cursor, c, if c == '(' { ')' } else { ']' }).ok_or(Fail::Value)?;
            } else if c == ';' {
                return Ok(cursor + 1);
            } else if c == '{' || c == '}' {
                return Err(Fail::Value);
            } else {
                cursor += 1;
            }
        }
        Err(Fail::Value)
    }

    /// `Flow.sequence(...)`: build backward so each statement starts with a known normal successor.
    fn sequence(
        &mut self,
        start: usize,
        end: usize,
        following: Option<usize>,
        breaking: Option<usize>,
        continuing: Option<usize>,
        cases: Option<usize>,
    ) -> R<Option<usize>> {
        let mut spans = vec![];
        let mut pos = self.skip(start, end);
        while pos < end {
            let stop = self.statement_end(pos, end)?;
            if stop > end {
                return Err(Fail::Value);
            }
            spans.push((pos, stop));
            pos = self.skip(stop, end);
        }
        let mut entry = following;
        for &(s, e) in spans.iter().rev() {
            entry = self.statement(s, e, entry, breaking, continuing, cases)?;
        }
        Ok(entry)
    }

    fn branch_successors(&mut self, condition: usize, branch: Option<usize>, following: Option<usize>) {
        self.nodes[condition].successors = [branch, following].iter().flatten().copied().collect();
    }

    /// `Flow.statement(...)`: connect branch, loop and switch entries; forward gotos are resolved after all labels exist.
    fn statement(
        &mut self,
        start: usize,
        end: usize,
        following: Option<usize>,
        breaking: Option<usize>,
        continuing: Option<usize>,
        cases: Option<usize>,
    ) -> R<Option<usize>> {
        self.enter()?;
        let r = self.statement_inner(start, end, following, breaking, continuing, cases);
        self.depth -= 1;
        r
    }

    fn statement_inner(
        &mut self,
        start: usize,
        end: usize,
        following: Option<usize>,
        breaking: Option<usize>,
        continuing: Option<usize>,
        cases: Option<usize>,
    ) -> R<Option<usize>> {
        let text = self.part.clean.clone();
        let text = &text[..];
        if text[start] == '{' {
            return self.sequence(start + 1, end - 1, following, breaking, continuing, cases);
        }
        let kind: String = ident_after(&text[start..], &self.pats.ident_start).map(|w| w.iter().collect()).unwrap_or_default();
        if matches!(kind.as_str(), "if" | "while" | "for" | "switch") {
            let (opening, stop) = self.condition(start + kind.len())?;
            let body = self.skip(stop, end);
            let body_end = self.statement_end(body, end)?;
            if kind == "if" {
                let other = self.skip(body_end, end);
                let alternate = if self.pats.else_.match_at(text, other).is_some() {
                    let b = self.skip(other + 4, end);
                    self.statement(b, end, following, breaking, continuing, cases)?
                } else {
                    following
                };
                let branch = self.statement(body, body_end, following, breaking, continuing, cases)?;
                return Ok(Some(self.node(opening + 1, stop - 1, &[branch, alternate])?));
            }
            if kind == "switch" {
                self.cases.push(vec![]);
                let list = self.cases.len() - 1;
                self.statement(body, body_end, following, following, continuing, Some(list))?;
                let labels = self.cases[list].clone();
                let mut destinations: Vec<Option<usize>> = labels.iter().map(|&(i, _)| Some(i)).collect();
                if !labels.iter().any(|&(_, d)| d) {
                    destinations.push(following);
                }
                return Ok(Some(self.node(opening + 1, stop - 1, &destinations)?));
            }
            if kind == "for" {
                let header = &text[opening + 1..stop - 1];
                let semis: Vec<usize> =
                    header.iter().enumerate().filter(|(_, &c)| c == ';').map(|(k, _)| opening + 1 + k).collect();
                if semis.len() != 2 {
                    return Err(Fail::Value);
                }
                let condition = self.node(semis[0] + 1, semis[1], &[])?;
                let step = self.node(semis[1] + 1, stop - 1, &[Some(condition)])?;
                let branch = self.statement(body, body_end, Some(step), following, Some(step), cases)?;
                self.branch_successors(condition, branch, following);
                return Ok(Some(self.node(opening + 1, semis[0], &[Some(condition)])?));
            }
            let condition = self.node(opening + 1, stop - 1, &[])?;
            let branch = self.statement(body, body_end, Some(condition), following, Some(condition), cases)?;
            self.branch_successors(condition, branch, following);
            return Ok(Some(condition));
        }
        if kind == "do" {
            let body = self.skip(start + 2, end);
            let body_end = self.statement_end(body, end)?;
            let (opening, stop) = self.condition(body_end)?;
            let condition = self.node(opening + 1, stop - 1, &[])?;
            let branch = self.statement(body, body_end, Some(condition), following, Some(condition), cases)?;
            self.branch_successors(condition, branch, following);
            return Ok(branch);
        }
        let slice = &text[start..end];
        if let Some(l) = self.pats.label_full.match_at(slice, 0) {
            let label: Text = slice[l[2].unwrap()..l[3].unwrap()].to_vec();
            let index = self.node(start, end, &[following])?;
            let is_default = label == cs("default");
            if is_default || self.pats.case_.match_at(&label, 0).is_some() {
                let list = cases.ok_or(Fail::Value)?;
                self.cases[list].push((index, is_default));
            } else {
                if self.labels.iter().any(|(l, _)| *l == label) {
                    return Err(Fail::Value);
                }
                self.labels.push((label, index));
            }
            self.nodes[index].uses.clear();
            return Ok(Some(index));
        }
        if kind == "goto" {
            let m = self.pats.goto_.match_at(slice, 0).ok_or(Fail::Value)?;
            let label = slice[m[2].unwrap()..m[3].unwrap()].to_vec();
            let index = self.node(start, end, &[])?;
            self.gotos.push((index, label));
            self.nodes[index].uses.clear();
            return Ok(Some(index));
        }
        if kind == "break" || kind == "continue" {
            let destination = if kind == "break" { breaking } else { continuing };
            return Ok(Some(self.node(start, end, &[destination])?));
        }
        let next: &[Option<usize>] = if kind == "return" { &[] } else { &[following] };
        Ok(Some(self.node(start, end, next)?))
    }

    /// `Flow.at(pos)`: the first node whose span holds `pos`.
    pub fn at(&self, pos: usize) -> Option<&Node> {
        self.nodes.iter().find(|n| n.start <= pos && pos < n.end)
    }

    /// `Flow.dead(variable, pos)`: `variable` is not live on entry to the node holding `pos`.
    pub fn dead(&self, variable: &[char], pos: usize) -> bool {
        self.at(pos).map_or(false, |n| !n.live.contains(variable))
    }
}

/// `re.search(IDENT, text)`: some `[A-Za-z_]` occurs in the text.
fn has_ident(t: &[char]) -> bool {
    t.iter().any(|&c| c.is_ascii_alphabetic() || c == '_')
}

pub fn function_volatile(part: &View) -> Text {
    let region = &part.clean[part.opening..part.end.min(part.clean.len())];
    let cast = rx(&[&cs(r"\(\s*volatile\s+(?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\*+\s*\)")], 0);
    let mut out = vec![];
    let mut last = 0;
    for m in cast.find_all(region) {
        out.extend_from_slice(&region[last..m[0].unwrap()]);
        out.push(' ');
        last = m[1].unwrap();
    }
    out.extend_from_slice(&region[last..]);
    out
}

/// Whether the analysis can run before a caller collects declaration candidates.
/// Only explicit ordinary locals can opt in to analysis of unrelated volatile accesses.
pub(crate) fn permits_flow(part: &View, unrelated_candidates: Option<&[Decl]>) -> bool {
    if rx(&[&cs(r"\b(?:asm|__asm__|setjmp|_setjmp|sigsetjmp|longjmp)\b")], 0).search(&part.clean, 0).is_some() {
        return false;
    }
    if rx(&[&cs(r"\bvolatile\b")], 0).search(&function_volatile(part), 0).is_none() {
        return true;
    }
    unrelated_candidates.is_some_and(|decls| {
        !decls.is_empty() && {
            let ordinary = locals_for(part);
            decls.iter().all(|d| ordinary.contains(d))
        }
    })
}

/// `analyze(source, name, declarations=None, allow_unrelated_volatile=False)`: conservative liveness, or `None` ("no
/// advice") for extensions and escaped control flow. Nesting beyond [`MAX_DEPTH`] also gives `None`; use
/// [`analyze_checked`] to tell that apart.
pub fn analyze(source: &[char], name: &[char], declarations: Option<&[Decl]>, allow_unrelated_volatile: bool) -> Option<Flow> {
    analyze_checked(source, name, declarations, allow_unrelated_volatile).unwrap_or(None)
}

/// [`analyze`], with `Err(TooDeep)` where the nesting is beyond what this port follows.
pub fn analyze_checked(
    source: &[char],
    name: &[char],
    declarations: Option<&[Decl]>,
    allow_unrelated_volatile: bool,
) -> Result<Option<Flow>, TooDeep> {
    let part = match view(source, name) {
        Some(p) => p,
        None => return Ok(None),
    };
    if !permits_flow(&part, declarations.filter(|_| allow_unrelated_volatile)) {
        return Ok(None);
    }
    match Flow::new(part, declarations) {
        Ok(f) => Ok(Some(f)),
        Err(Fail::Value) => Ok(None),
        Err(Fail::Deep) => Err(TooDeep),
    }
}

/// `disjoint(flow, left, right)`: two locals may share storage only if neither is live/defined alongside the other.
pub fn disjoint(flow: &Flow, left: &Decl, right: &Decl) -> bool {
    let (a, b) = (left.name(&flow.part), right.name(&flow.part));
    flow.nodes.iter().all(|n| {
        let both = |x: &[char]| n.live.contains(x) || n.defines.contains(x);
        !(both(a) && both(b))
    })
}

fn trim_suffix(name: &[char]) -> &[char] {
    let mut end = name.len();
    while end > 0 && name[end - 1].is_ascii_digit() {
        end -= 1;
    }
    if end < name.len() && end > 0 && name[end - 1] == '_' {
        &name[..end - 1]
    } else {
        name
    }
}

/// `hints(source, name)`: possible lifetime groupings, as advice strings.
pub fn hints(source: &[char], name: &[char]) -> Vec<Text> {
    let flow = match analyze(source, name, None, false) {
        Some(f) => f,
        None => return vec![],
    };
    let active: Vec<&Decl> = flow.locals.iter().filter(|d| !refs(&flow.part, d).is_empty()).collect();
    let mut result: Vec<Text> = vec![];
    let mut pairs = 0;
    'outer: for (i, left) in active.iter().enumerate() {
        for right in &active[i + 1..] {
            if left.type_(&flow.part) == right.type_(&flow.part)
                && trim_suffix(left.name(&flow.part)) == trim_suffix(right.name(&flow.part))
                && disjoint(&flow, left, right)
            {
                let line = format!(
                    "{} / {}: non-overlapping scalar lifetimes; try a shared local and verify.",
                    left.name(&flow.part).iter().collect::<String>(),
                    right.name(&flow.part).iter().collect::<String>()
                );
                result.push(cs(&line));
                pairs += 1;
                if pairs == 3 {
                    break 'outer;
                }
            }
        }
    }
    let body = flow.part.body();
    if rx(&[&cs(r"\bif\s*\(")], 0).search(body, 0).is_some() && rx(&[&cs(r"\(\s*(?:s16|short)\s*\)")], 0).search(body, 0).is_some() {
        result.push(cs("A branch-specific scalar is narrowed later. If register allocation or call setup is the remaining miss, try separate branch-local lifetimes, then dependency-safe embedded assignments or a typed inlined call/count helper. Keep original m2c names until the normal judge verifies a candidate; this hint does not rewrite the draft."));
    }
    result
}

/// The differential test's wire encoding of a flow: `(entry, [(start, end, uses, defines, successors, live)...],
/// [(start, end, name)...], [(label, node)...], [(node, label)...])`.
pub fn encode(flow: &Flow) -> String {
    use super::fmt::*;
    let names = |set: &BTreeSet<Text>| list(&set.iter().collect::<Vec<_>>(), |n| s(n));
    let nodes = list(&flow.nodes, |n| {
        tuple(&[
            n.start.to_string(),
            n.end.to_string(),
            names(&n.uses),
            names(&n.defines),
            list(&n.successors.iter().collect::<Vec<_>>(), |x| x.to_string()),
            names(&n.live),
        ])
    });
    let locals = list(&flow.locals, |d| tuple(&[d.start.to_string(), d.end.to_string(), s(d.name(&flow.part))]));
    let labels = list(&flow.labels, |(l, i)| tuple(&[s(l), i.to_string()]));
    let gotos = list(&flow.gotos, |(i, l)| tuple(&[i.to_string(), s(l)]));
    tuple(&[opt(flow.entry, |e| e.to_string()), nodes, locals, labels, gotos])
}

/// Dispatch for tests/modgen/local_flow.py (`analyze` takes the declarations as indexes into `locals_for`).
pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let known = ["local_flow.analyze", "local_flow.hints", "local_flow.reachability", "local_flow.dead", "local_flow.disjoint"];
    if !known.contains(&name) {
        return Some("ni".to_string());
    }
    let (source, func) = (text(a[0]), text(a[1]));
    Some(match name {
        "local_flow.analyze" => {
            let picks: Option<Vec<usize>> = if a[2] == "none" { None } else { Some(items(a[2]).iter().map(|x| int(x) as usize).collect()) };
            let decls: Option<Vec<Decl>> = match &picks {
                None => None,
                Some(p) => {
                    let part = view(&source, &func)?;
                    let all = locals_for(&part);
                    Some(p.iter().filter_map(|&k| all.get(k).cloned()).collect())
                }
            };
            match analyze_checked(&source, &func, decls.as_deref(), boolean(a[3])) {
                Err(TooDeep) => "ni".to_string(),
                Ok(None) => "none".to_string(),
                Ok(Some(f)) => encode(&f),
            }
        }
        "local_flow.hints" => match analyze_checked(&source, &func, None, false) {
            Err(TooDeep) => "ni".to_string(),
            Ok(_) => list(&hints(&source, &func), |h| s(h)),
        },
        "local_flow.reachability" => match analyze_checked(&source, &func, None, false) {
            Err(TooDeep) => "ni".to_string(),
            Ok(None) => "none".to_string(),
            Ok(Some(f)) => {
                let (order, preds) = f.reachability();
                tuple(&[
                    list(&order, |x| x.to_string()),
                    list(&order, |k| tuple(&[k.to_string(), list(&preds[k], |x| x.to_string())])),
                ])
            }
        },
        "local_flow.dead" => match analyze_checked(&source, &func, None, false) {
            Err(TooDeep) => "ni".to_string(),
            Ok(None) => "none".to_string(),
            Ok(Some(f)) => b(f.dead(&text(a[2]), int(a[3]).max(0) as usize)),
        },
        _ => match analyze_checked(&source, &func, None, false) {
            Err(TooDeep) => "ni".to_string(),
            Ok(None) => "none".to_string(),
            Ok(Some(f)) => {
                let (i1, i2) = (int(a[2]) as usize, int(a[3]) as usize);
                match (f.locals.get(i1), f.locals.get(i2)) {
                    (Some(l), Some(r)) => b(disjoint(&f, l, r)),
                    _ => "ni".to_string(),
                }
            }
        },
    })
}
