//! goto_paths_written_out.py: m2c's jumps into other arms' tails, written as the paths they run, each in its own place.
//! Public Python-named function: `variants(source, name)`. Statements are arena ids (`goto_structure_repairs::Arena`), so
//! the Python's `is` / `id()` comparisons are id comparisons; a statement list has an id too, and the writer adds the
//! top-level list (the function's statements after its declarations) as a list of its own.
//! `None` (ni) where Python raises (`find` of a function that is gone, a missing `{`). The Python's `RecursionError`
//! (about 1000 nested frames) is not reproduced: such input is not generated.
use super::csource::{blank, find, strip};
use super::goto_structure_repairs::Arena;
use super::inverted_guard_ladder;
use super::pattern_repairs::{close, group, re, re_m, slice, slice_from};
use crate::scan::py_isspace;
use std::cell::Cell;
use std::collections::HashMap;

type Text = Vec<char>;
type Lines = Vec<String>;

const FAMILY: &str = "goto_paths_written_out";
const LITERALS: &str = "goto_paths_literals";
const KEPT: &str = "goto_paths_kept_label";
const MAX_STATEMENTS: usize = 400;
const LIMIT: usize = 6;
const LITERAL: &str = r"-?(?:0[xX][0-9a-fA-F]+|\d+)[uUlL]*";
const DECLARATION: &str = r"\s*(?!return\b|goto\b|else\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)[A-Za-z_]\w*\s*[;=,\[]";

struct Decline;
type R<T> = Result<T, Decline>;

fn tx(s: &str) -> Text {
    s.chars().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}
fn is_loop(kind: &str) -> bool {
    matches!(kind, "do" | "while" | "for" | "switch")
}
fn declaration(text: &[char]) -> bool {
    re(DECLARATION).match_at(text, 0).is_some()
}
fn strip_str(s: &str) -> &str {
    s.trim_matches(py_isspace)
}
fn lstrip_str(s: &str) -> &str {
    s.trim_start_matches(py_isspace)
}
fn rfind(t: &[char], c: char, end: usize) -> Option<usize> {
    t[..end.min(t.len())].iter().rposition(|&x| x == c)
}
fn find_char(t: &[char], c: char, from: usize, to: usize) -> Option<usize> {
    (from..to.min(t.len())).find(|&i| t[i] == c)
}

struct Writer<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    lists: Vec<Vec<usize>>,
    written: Cell<usize>,
    here: HashMap<usize, Vec<(usize, usize)>>,
    labels: HashMap<Text, usize>,
}

impl<'a> Writer<'a> {
    fn new(source: &'a [char], clean: &'a [char], arena: &'a Arena, top: Vec<usize>) -> R<Writer<'a>> {
        let mut lists = arena.lists.clone();
        lists.push(top);
        let top_id = lists.len() - 1;
        let mut w = Writer { source, clean, arena, lists, written: Cell::new(0), here: HashMap::new(), labels: HashMap::new() };
        w.index(top_id, vec![])?;
        Ok(w)
    }

    fn kind(&self, s: usize) -> &'static str {
        self.arena.sts[s].kind
    }

    fn children(&self, s: usize) -> Vec<usize> {
        let st = &self.arena.sts[s];
        [&st.then, &st.other, &st.body].into_iter().flatten().map(|p| p.list).collect()
    }

    fn index(&mut self, list: usize, follow_of: Vec<(usize, usize)>) -> R<()> {
        let items = self.lists[list].clone();
        for (i, &s) in items.iter().enumerate() {
            let mut here = vec![(list, i)];
            here.extend(follow_of.iter().copied());
            self.here.insert(s, here.clone());
            if self.kind(s) == "label" {
                let name = self.arena.sts[s].name.clone().unwrap_or_default();
                if self.labels.contains_key(&name) {
                    return Err(Decline);
                }
                self.labels.insert(name, s);
            }
            for child in self.children(s) {
                self.index(child, here.clone())?;
            }
        }
        Ok(())
    }

    /// `path(stmts, follow, seen)`: what runs from the head of `stmts`, then `follow`; a `goto` goes on at its label.
    fn path(&self, stmts: &[usize], follow: &[usize], seen: &[Text]) -> R<Vec<usize>> {
        let mut out = vec![];
        for &s in stmts {
            if self.kind(s) == "label" {
                continue;
            }
            if self.kind(s) == "goto" {
                out.extend(self.target(s, seen)?);
                return Ok(out);
            }
            out.push(s);
        }
        out.extend_from_slice(follow);
        Ok(out)
    }

    fn target(&self, jump: usize, seen: &[Text]) -> R<Vec<usize>> {
        let Some(name) = self.arena.sts[jump].target.clone() else { return Err(Decline) };
        let Some(&label) = self.labels.get(&name) else { return Err(Decline) };
        if seen.contains(&name) || self.arena.sts[label].start < self.arena.sts[jump].start {
            return Err(Decline);
        }
        let here = &self.here[&label];
        let mut seen2 = seen.to_vec();
        seen2.push(name);
        let mut follow: Vec<usize> = vec![];
        for &(list, i) in here[1..].iter().rev() {
            follow = self.path(&self.lists[list][i + 1..], &follow, &seen2)?;
        }
        let (list, i) = here[0];
        self.path(&self.lists[list][i + 1..], &follow, &seen2)
    }

    fn text(&self, s: usize) -> String {
        st(strip(slice(self.source, self.arena.sts[s].start, self.arena.sts[s].end)))
    }

    fn returns(&self, nodes: &[usize]) -> bool {
        match nodes.last() {
            Some(&n) => self.kind(n) == "simple" && re(r"return\b").match_at(&tx(&self.text(n)), 0).is_some(),
            None => false,
        }
    }

    fn common(left: &[usize], right: &[usize]) -> usize {
        let mut n = 0;
        while n < left.len().min(right.len()) && left[left.len() - 1 - n] == right[right.len() - 1 - n] {
            n += 1;
        }
        n
    }

    fn exits(&self, stmts: &[usize]) -> bool {
        matches!(stmts.last(), Some(&s) if self.kind(s) == "goto")
    }

    fn render(&self, stmts: &[usize], follow: &[usize], depth: usize) -> R<Lines> {
        let mut lines: Lines = vec![];
        for (i, &s) in stmts.iter().enumerate() {
            if self.kind(s) == "label" {
                continue;
            }
            let rest = self.path(&stmts[i + 1..], follow, &[])?;
            if self.kind(s) == "goto" {
                if stmts[i + 1..].iter().any(|&l| self.kind(l) != "label") {
                    return Err(Decline);
                }
                let jump = self.target(s, &[])?;
                let leaving = self.leaving(&jump, follow)?;
                lines.extend(self.nodes(&leaving, follow, depth)?);
                return Ok(lines);
            }
            let siblings = stmts[i + 1..].iter().any(|&l| self.kind(l) != "label");
            let node = &self.arena.sts[s];
            if self.kind(s) == "if" && node.other.is_none() && siblings && self.exits(&self.lists[node.then.as_ref().unwrap().list]) {
                let tail = self.shared_end(s, &stmts[i + 1..], &rest, follow)?;
                let mut after = tail.clone();
                after.extend_from_slice(follow);
                let then_lines = self.render(&self.lists[node.then.as_ref().unwrap().list], &after, depth + 1)?;
                let else_lines = self.render(&stmts[i + 1..stmts.len() - tail.len()], &after, depth + 1)?;
                lines.extend(self.choice(s, then_lines, else_lines, depth));
                lines.extend(self.render(&tail, follow, depth)?);
                return Ok(lines);
            }
            lines.extend(self.one(s, &rest, depth)?);
            if self.returns(&[s]) {
                break;
            }
        }
        Ok(lines)
    }

    fn shared_end(&self, s: usize, siblings: &[usize], rest: &[usize], follow: &[usize]) -> R<Vec<usize>> {
        let then = &self.lists[self.arena.sts[s].then.as_ref().unwrap().list];
        let then_path = self.path(then, rest, &[])?;
        let mut count = Self::common(&then_path, rest) as i64 - follow.len() as i64;
        count = count.max(0).min(siblings.len() as i64 - 1);
        while count > 0 {
            let c = count as usize;
            // `rest[len(rest) - len(follow) - count:]`: a negative start counts from the end, as Python slices do
            let mut start = rest.len() as i64 - follow.len() as i64 - count;
            if start < 0 {
                start = (start + rest.len() as i64).max(0);
            }
            let tail_siblings = &siblings[siblings.len() - c..];
            let tail_rest = &rest[(start as usize).min(rest.len())..];
            if tail_siblings.iter().zip(tail_rest.iter()).any(|(a, b)| a != b) {
                count -= 1;
            } else {
                break;
            }
        }
        Ok(siblings[siblings.len() - count.max(0) as usize..].to_vec())
    }

    fn leaving(&self, path: &[usize], follow: &[usize]) -> R<Vec<usize>> {
        let shared = Self::common(path, follow);
        if shared == follow.len() {
            return Ok(path[..path.len() - shared].to_vec());
        }
        if !self.returns(path) {
            return Err(Decline);
        }
        Ok(path.to_vec())
    }

    fn nodes(&self, nodes: &[usize], follow: &[usize], depth: usize) -> R<Lines> {
        let mut lines = vec![];
        for (k, &s) in nodes.iter().enumerate() {
            let mut rest = nodes[k + 1..].to_vec();
            rest.extend_from_slice(follow);
            lines.extend(self.one(s, &rest, depth)?);
        }
        Ok(lines)
    }

    fn one(&self, s: usize, rest: &[usize], depth: usize) -> R<Lines> {
        self.written.set(self.written.get() + 1);
        if self.written.get() > MAX_STATEMENTS {
            return Err(Decline);
        }
        let pad = "    ".repeat(depth);
        let node = &self.arena.sts[s];
        match node.kind {
            "if" => {
                let then = self.render(&self.lists[node.then.as_ref().unwrap().list], rest, depth + 1)?;
                let other = match &node.other {
                    Some(o) => self.render(&self.lists[o.list], rest, depth + 1)?,
                    None => vec![],
                };
                Ok(self.choice(s, then, other, depth))
            }
            "simple" => {
                if declaration(slice(self.clean, node.start, node.end)) {
                    return Err(Decline);
                }
                Ok(vec![format!("{pad}{}", self.text(s))])
            }
            "block" => {
                let inner = self.render(&self.lists[node.body.as_ref().unwrap().list], rest, depth + 1)?;
                let mut out = vec![format!("{pad}{{")];
                out.extend(inner);
                out.push(format!("{pad}}}"));
                Ok(out)
            }
            k if is_loop(k) && !self.walk_has_jump_or_label(s) => Ok(vec![format!("{pad}{}", self.text(s))]),
            _ => Err(Decline),
        }
    }

    fn walk_has_jump_or_label(&self, s: usize) -> bool {
        self.arena.walked(&[s]).iter().any(|&(c, _)| matches!(self.kind(c), "goto" | "label"))
    }

    fn choice(&self, s: usize, then: Lines, other: Lines, depth: usize) -> Lines {
        let pad = "    ".repeat(depth);
        let (a, b) = self.arena.sts[s].cond.unwrap();
        let condition = strip_str(&st(slice(self.source, a, b))).to_string();
        let mut lines = vec![format!("{pad}if ({condition}) {{")];
        lines.extend(then);
        if !other.is_empty() {
            let inner = format!("{pad}    ");
            if other[0].starts_with(&format!("{inner}if (")) && single_if(&other, &inner) {
                let shifted: Lines = other.iter().map(|l| l.chars().skip(4).collect()).collect();
                lines.push(format!("{pad}}} else {}", lstrip_str(&shifted[0])));
                lines.extend(shifted.into_iter().skip(1));
                return lines;
            }
            lines.push(format!("{pad}}} else {{"));
            lines.extend(other);
        }
        lines.push(format!("{pad}}}"));
        lines
    }
}

fn single_if(lines: &[String], pad: &str) -> bool {
    let heads: Vec<&String> = lines.iter().filter(|l| l.starts_with(pad) && !l.starts_with(&format!("{pad} "))).collect();
    let close = format!("{pad}}}");
    let else_ = format!("{pad}}} else");
    match heads.last() {
        Some(last) => **last == close && heads.iter().skip(1).all(|l| **l == close || l.starts_with(&else_)),
        None => false,
    }
}

/// `_propagate(lines, local)`.
fn propagate(lines: &[String], local: &str) -> Option<Lines> {
    let assign = re(&format!(r"(?:\s*{local}\s*=\s*({LITERAL})\s*;)\Z"));
    let store = re(&format!(r"(?:(\s*[^=;{{}}]*[^=;{{}}<>!+\-*/%&|^\s]\s*=\s*){local}\s*;)\Z"));
    let word = re(&format!(r"\b{local}\b"));
    let mut value: Option<String> = None;
    let mut dirty = false;
    let mut outer: Vec<(Option<String>, bool)> = vec![];
    let mut out: Lines = vec![];
    let mut replaced = 0;
    for line in lines {
        let text = strip_str(line);
        let chars = tx(line);
        if text.starts_with('}') && !outer.is_empty() {
            if text.ends_with('{') {
                value = outer.last().unwrap().0.clone();
                out.push(line.clone());
                continue;
            }
            let (before, was) = outer.pop().unwrap();
            if dirty {
                value = None;
                dirty = true;
            } else {
                value = before;
                dirty = was;
            }
        }
        if let Some(found) = assign.match_at(&chars, 0) {
            value = Some(st(group(&chars, &found, 1)));
            dirty = true;
        } else if word.search(&chars, 0).is_some() {
            let Some(usage) = store.match_at(&chars, 0) else { return None };
            let lhs = group(&chars, &usage, 1);
            if word.search(lhs, 0).is_some() {
                return None;
            }
            let Some(v) = &value else { return None };
            out.push(format!("{}{v};", st(lhs)));
            replaced += 1;
        } else {
            out.push(line.clone());
        }
        if text.ends_with('{') {
            outer.push((value.clone(), dirty));
            dirty = false;
        }
    }
    if replaced > 0 { Some(out) } else { None }
}

/// `_repeats(body, local)`.
fn repeats(body: &[char], local: &str) -> bool {
    let clean = blank(body);
    let word = re(&format!(r"\b{local}\b"));
    for hit in re(r"\b(?:for|while|do|switch)\b").find_all(&clean) {
        let (hs, he) = (hit[0].unwrap(), hit[1].unwrap());
        let brace = find_char(&clean, '{', he, clean.len());
        let end = brace.and_then(|b| close(&clean, b, '{', '}'));
        let is_do = st(slice(&clean, hs, he)) == "do";
        let stop: Option<isize> = if end.is_some() && is_do {
            Some(find_char(&clean, ';', end.unwrap(), clean.len()).map_or(-1, |p| p as isize))
        } else {
            end.map(|e| e as isize)
        };
        let to = match stop {
            Some(s) if s > 0 => s as usize,
            _ => clean.len(),
        };
        if word.search(slice(&clean, hs, to), 0).is_some() {
            return true;
        }
    }
    false
}

/// `_literals(source, name)`; `Err` where Python raises.
fn literals(source: &[char], name: &[char]) -> Result<Option<Text>, ()> {
    let sp = find(source, name).ok_or(())?;
    let (head, mut body, tail) = (&source[..sp.0], source[sp.0..sp.1].to_vec(), &source[sp.1..]);
    let opening = body.iter().position(|&c| c == '{');
    let from = match opening {
        Some(o) => o,
        None => body.len().saturating_sub(1),
    };
    let mut changed = false;
    let declared: Vec<String> = re_m(r"^[ \t]*(?:u8|s8|u16|s16|u32|s32|int|short|char)[ \t]+([A-Za-z_]\w*)[ \t]*;[ \t]*$")
        .find_all(slice_from(&body, from))
        .iter()
        .map(|m| st(group(slice_from(&body, from), m, 1)))
        .collect();
    for local in declared {
        let pattern = re_m(&format!(r"^[ \t]*[A-Za-z_]\w*[ \t]+{local}[ \t]*;[ \t]*\n"));
        let rest: Text = match pattern.search(&body, 0) {
            Some(m) => [&body[..m[0].unwrap()], &body[m[1].unwrap()..]].concat(),
            None => body.clone(),
        };
        if re(&format!(r"\b{local}\s*=\s*{LITERAL}\s*;")).search(&rest, 0).is_none() || repeats(&rest, &local) {
            continue;
        }
        let lines: Lines = st(&rest).split('\n').map(String::from).collect();
        if let Some(lines) = propagate(&lines, &local) {
            body = tx(&lines.join("\n"));
            changed = true;
        }
    }
    Ok(if changed { Some([head, &body[..], tail].concat()) } else { None })
}

fn replace_range(text: &[char], from: usize, to: usize, with: &[char]) -> Text {
    [&text[..from.min(text.len())], with, &text[to.min(text.len())..]].concat()
}

fn replace_all(text: &[char], old: &str, new: &str) -> Text {
    let (o, n) = (tx(old), tx(new));
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if text[i..].starts_with(&o) {
            out.extend_from_slice(&n);
            i += o.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `_written(source, name)`; `Err` where Python raises.
fn written(source: &[char], name: &[char]) -> Result<Option<Text>, ()> {
    let Some(sp) = find(source, name) else { return Ok(None) };
    let clean = blank(source);
    let Some(opening) = find_char(&clean, '{', sp.0, sp.1) else { return Ok(None) };
    let Some(end) = close(&clean, opening, '{', '}') else { return Ok(None) };
    let body = slice(&clean, opening, end);
    if re(r"\bgoto\b").search(body, 0).is_none()
        || re_m(r"^\s*#|&&\s*[A-Za-z_]\w*\s*[;,)]\s*$|\b(?:asm|__asm__|setjmp)\b").search(body, 0).is_some()
    {
        return Ok(None);
    }
    let mut arena = Arena::empty();
    let Ok(list) = arena.parse(&clean, opening + 1, end - 1) else { return Ok(None) };
    let function = arena.lists[list].clone();
    if arena.walked(&function).iter().any(|&(s, in_loop)| in_loop && matches!(arena.sts[s].kind, "goto" | "label")) {
        return Ok(None);
    }
    let mut first = 0;
    while first < function.len() && arena.sts[function[first]].kind == "simple" && declaration(slice(&clean, arena.sts[function[first]].start, arena.sts[function[first]].end)) {
        first += 1;
    }
    let statements = function[first..].to_vec();
    if statements.is_empty() {
        return Ok(None);
    }
    let writer = match Writer::new(source, &clean, &arena, statements.clone()) {
        Ok(w) => w,
        Err(_) => return Ok(None),
    };
    let Ok(lines) = writer.render(&statements, &[], 1) else { return Ok(None) };
    let first_start = arena.sts[statements[0]].start;
    let mut start = rfind(source, '\n', first_start).map_or(0, |p| p + 1);
    if !strip(slice(source, start, first_start)).is_empty() {
        start = first_start;
    }
    let out: Text = [&source[..start], &tx(&lines.join("\n"))[..], &tx("\n")[..], &source[end - 1..]].concat();
    let cleaned = blank(&out);
    if re(r"\bgoto\b").search(slice_from(&cleaned, opening), 0).is_some() {
        return Ok(None);
    }
    Ok(Some(out))
}

/// `_shared_tail(source, s)`: the last statements both braced arms run, as (then's, else's).
fn shared_tail(source: &[char], arena: &Arena, s: usize) -> (Vec<usize>, Vec<usize>) {
    let node = &arena.sts[s];
    let (Some(then), Some(other)) = (&node.then, &node.other) else { return (vec![], vec![]) };
    if node.kind != "if" || !then.block || !other.block {
        return (vec![], vec![]);
    }
    let (left, right) = (&arena.lists[then.list], &arena.lists[other.list]);
    let mut n = 0;
    while n + 1 < left.len() && n < right.len() {
        let (a, b) = (left[left.len() - 1 - n], right[right.len() - 1 - n]);
        let text = slice(source, arena.sts[a].start, arena.sts[a].end);
        let squeeze = |t: &[char]| -> String { st(t).split(|c: char| py_isspace(c)).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ") };
        if !matches!(arena.sts[a].kind, "simple" | "jump")
            || arena.sts[b].kind != arena.sts[a].kind
            || text.starts_with(&tx("__kept"))
            || declaration(text)
            || squeeze(text) != squeeze(slice(source, arena.sts[b].start, arena.sts[b].end))
        {
            break;
        }
        n += 1;
    }
    if n > 0 {
        (left[left.len() - n..].to_vec(), right[right.len() - n..].to_vec())
    } else {
        (vec![], vec![])
    }
}

/// `_hoist_tails(source, name)`; `Err` where Python raises.
fn hoist_tails(source: &[char], name: &[char]) -> Result<Text, ()> {
    let mut source = source.to_vec();
    for _ in 0..40 {
        let sp = find(&source, name).ok_or(())?;
        let clean = blank(&source);
        let opening = find_char(&clean, '{', sp.0, sp.1).ok_or(())?;
        let end = close(&clean, opening, '{', '}').ok_or(())?;
        let mut arena = Arena::empty();
        let Ok(list) = arena.parse(&clean, opening + 1, end - 1) else { return Ok(source) };
        let mut order: Vec<usize> = vec![];
        let mut block_ids = vec![];
        arena.blocks(list, &mut block_ids);
        for b in block_ids {
            order.extend(arena.lists[b].iter().copied());
        }
        let mut found = None;
        for &s in order.iter().rev() {
            let (ours, theirs) = shared_tail(&source, &arena, s);
            if !ours.is_empty() {
                found = Some((s, ours, theirs));
                break;
            }
        }
        let Some((s, ours, theirs)) = found else { return Ok(source) };
        let (s_start, s_end) = (arena.sts[s].start, arena.sts[s].end);
        let line_start = rfind(&source, '\n', s_start).map_or(0, |p| p + 1);
        let indent: Text = source[line_start..].iter().copied().take_while(|&c| c == ' ' || c == '\t').collect();
        let mut moved: Text = vec![];
        for &t in &ours {
            moved.push('\n');
            moved.extend_from_slice(&indent);
            moved.extend_from_slice(slice(&source, arena.sts[t].start, arena.sts[t].end));
        }
        let mut text: Text = [&source[..s_end], &moved[..], &source[s_end..]].concat();
        let mut all: Vec<usize> = ours.iter().chain(theirs.iter()).copied().collect();
        all.sort_by_key(|&t| std::cmp::Reverse(arena.sts[t].start));
        for t in all {
            let (ts, te) = (arena.sts[t].start, arena.sts[t].end);
            // `text.rfind('\n', 0, t.start)` is -1 when absent: `start = -1` then slices `text[:-1]`
            let line: isize = rfind(&text, '\n', ts).map_or(-1, |p| p as isize);
            let start: isize = if strip(slice(&text, (line + 1) as usize, ts)).is_empty() { line } else { ts as isize };
            let keep = if start < 0 { text.len().saturating_sub(1) } else { (start as usize).min(text.len()) };
            text = [&text[..keep], &text[te.min(text.len())..]].concat();
        }
        source = super::csource::sub(&re(r"\}\s*else\s*\{\s*\}"), &text, &tx("}"));
    }
    Ok(source)
}

/// `_keeping(source, name, label)`; `Err` where Python raises.
fn keeping(source: &[char], name: &[char], label: &str) -> Result<Option<Text>, ()> {
    let sp = find(source, name).ok_or(())?;
    let clean = slice(&blank(source), sp.0, sp.1).to_vec();
    let jumps = re(&format!(r"\bgoto\s+{label}\s*;")).find_all(&clean);
    let places = re(&format!(r"(?<![\w.>?:]){label}\s*:(?!:)")).find_all(&clean);
    if jumps.is_empty() || places.len() != 1 || st(source).contains("__kept") {
        return Ok(None);
    }
    let mut edits: Vec<(usize, usize, Text)> = jumps.iter().map(|m| (m[0].unwrap(), m[1].unwrap(), tx("return __kept_jump;"))).collect();
    edits.push((places[0][0].unwrap(), places[0][1].unwrap(), tx("__kept_label();")));
    edits.sort();
    let mut text = source.to_vec();
    for (start, stop, replacement) in edits.iter().rev() {
        text = [&text[..(sp.0 + start).min(text.len())], &replacement[..], &text[(sp.0 + stop).min(text.len())..]].concat();
    }
    let Some(out) = written(&text, name)? else { return Ok(None) };
    if st(&out).matches("__kept_label();").count() != 1 {
        return Ok(None);
    }
    let out = hoist_tails(&out, name)?;
    let out = replace_all(&out, "return __kept_jump;", &format!("goto {label};"));
    Ok(Some(replace_all(&out, "__kept_label();", &format!("{label}:"))))
}

fn run(source: &[char], name: &[char]) -> Result<Vec<(String, Text)>, ()> {
    let out = written(source, name)?;
    let mut results: Vec<(String, Text)> = match &out {
        Some(o) => vec![(FAMILY.to_string(), o.clone())],
        None => vec![],
    };
    let literal = match &out {
        Some(o) => literals(o, name)?,
        None => None,
    };
    if let Some(literal) = literal.filter(|l| !l.is_empty()) {
        for (_, text) in inverted_guard_ladder::variants(&literal, name).into_iter().take(2) {
            results.push((LITERALS.to_string(), text));
        }
        results.push((LITERALS.to_string(), literal));
    }
    if let Some(sp) = find(source, name) {
        let blanked = blank(source);
        let region = slice(&blanked, sp.0, sp.1);
        let mut labels: Vec<Text> = vec![];
        for m in re(r"\bgoto\s+([A-Za-z_]\w*)\s*;").find_all(region) {
            let l = group(region, &m, 1).to_vec();
            if !labels.contains(&l) {
                labels.push(l);
            }
        }
        if labels.len() > 1 {
            for label in labels.iter().take(LIMIT) {
                if let Some(text) = keeping(source, name, &st(label))? {
                    if Some(&text) != out.as_ref() {
                        results.push((KEPT.to_string(), text));
                    }
                }
            }
        }
    }
    Ok(results)
}

/// `variants(source, name)`; `None` where Python raises.
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    run(source, name).ok()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "goto_paths_written_out.variants" => {
            if a.len() != 2 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
