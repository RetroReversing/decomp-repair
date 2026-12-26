//! Rust-only repair: counted loops whose end returns, as m2c leaves them in the arms of a `switch`: each behind an `if (n > 0)`,
//! with a counter of its own, its result returned inside the guard and once more through a `goto` to another arm's return.
//!
//! ```c
//! i_2 = 0; r = 0;                                      r = 0;
//! if (n > 0) {                                         for (i = 0; i < n; i++) { ... }
//!     do { ... i_2 += 1; } while (i_2 < n);       ->   return r;
//!     return r;
//! }
//! goto block_9;       // elsewhere: block_9: v = r; return v;
//! ```
//!
//! The loop may be a `do`, a label with `if (i < n) goto top;`, or a label whose foot returns (`if (i >= n) { return r; } goto
//! top;`); a byte offset stepped beside the counter is `i * stride`. A jump to the loop's foot is `continue`, one that only
//! reaches a return is that return. All loops are written at once, and as every arm starts its counter again, over one
//! counter: a loop alone, or each with its own, moves the registers of the others (an N64 game's five-arm list walker, KMC
//! GCC 2.7.2: 4447 to 3075 together).
//!
//! Rule capability considered: `follows` and named labels let a rule read one loop and one jump, but which value a chain of
//! labels and copies returns, for a number of arms no pattern fixes, and whether the counters' lives are apart, needs the
//! statement tree. `m2c_goto_counted_loops` takes loops that go on after their end.
use super::integer_repair_support::{edit, view};
use super::m2c_unrolled_remainder_reroll::{lex, number, parse_body, Ex, Kind, Stmt};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "returned_counted_loops",
    families: &["returned_counted_loops"],
    needs: &["source", "name"],
    order: 63,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "returned_counted_loops";
const LOOPS: usize = 24;

fn plain(e: &Ex) -> &Ex {
    match e {
        Ex::Cast(_, a) => plain(a),
        _ => e,
    }
}

fn id(e: &Ex) -> Option<&str> {
    match plain(e) {
        Ex::Id(v) => Some(v),
        _ => None,
    }
}

fn slice(text: &[char], a: usize, b: usize) -> String {
    text[a..b].iter().collect()
}

fn mentions(text: &str, name: &str) -> bool {
    lex(&cs(text)).iter().any(|t| t.text == name)
}

/// `name = value` as (name, value).
fn set(s: &Stmt) -> Option<(&str, &Ex)> {
    match &s.kind {
        Kind::Expr(Ex::Assign(op, l, r)) if op == "=" => match l.as_ref() {
            Ex::Id(n) => Some((n, r)),
            _ => None,
        },
        _ => None,
    }
}

/// `name` and by how much, for `x += 4`, `x++` and `x = x + 4`.
fn step(s: &Stmt) -> Option<(&str, i64)> {
    match &s.kind {
        Kind::Expr(Ex::Assign(op, l, r)) if op == "+=" => match l.as_ref() {
            Ex::Id(n) => Some((n, number(r)?)),
            _ => None,
        },
        Kind::Expr(Ex::Un(op, a)) if op.contains("++") => Some((id(a)?, 1)),
        _ => {
            let (n, r) = set(s)?;
            match r {
                Ex::Bin(p, a, b) if p == "+" && matches!(a.as_ref(), Ex::Id(v) if v == n) => Some((n, number(b)?)),
                _ => None,
            }
        }
    }
}

struct Body<'a> {
    /// The source's text, comments and all, with the offsets of the tree.
    text: &'a [char],
    /// Where each label is: its list, and its place in it.
    labels: BTreeMap<&'a str, (&'a [Stmt], usize)>,
    locals: BTreeSet<String>,
}

fn labels<'a>(list: &'a [Stmt], out: &mut BTreeMap<&'a str, (&'a [Stmt], usize)>) {
    for (k, s) in list.iter().enumerate() {
        match &s.kind {
            Kind::Label(l) => {
                out.insert(l, (list, k));
            }
            Kind::If(_, a, b) => {
                labels(a, out);
                if let Some(b) = b {
                    labels(b, out);
                }
            }
            Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => labels(a, out),
            _ => {}
        }
    }
}

/// (label, its `goto`, whether an inner loop or `switch` is between it and the list).
fn gotos<'a>(stmts: &'a [Stmt], inner: bool, out: &mut Vec<(&'a str, &'a Stmt, bool)>) {
    for s in stmts {
        match &s.kind {
            Kind::Goto(l) => out.push((l, s, inner)),
            Kind::If(_, a, b) => {
                gotos(a, inner, out);
                if let Some(b) = b {
                    gotos(b, inner, out);
                }
            }
            Kind::Block(a) => gotos(a, inner, out),
            Kind::Do(a, _) | Kind::Other(a) => gotos(a, true, out),
            _ => {}
        }
    }
}

struct Loop {
    counter: String,
    replaced: Vec<(usize, usize, String)>,
}

impl<'a> Body<'a> {
    fn says(&self, s: &Stmt) -> String {
        slice(self.text, s.start, s.end)
    }

    /// What `return` gives back, or None for another statement.
    fn returned(&self, s: &Stmt) -> Option<String> {
        if !matches!(&s.kind, Kind::Other(inner) if inner.is_empty()) {
            return None;
        }
        let said = self.says(s);
        let rest = said.strip_prefix("return")?;
        if rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') {
            return None;
        }
        Some(rest.strip_suffix(';')?.trim().to_string())
    }

    /// The value returned when the function goes on at `list[k]`, when nothing but jumps and copies into locals is before it.
    fn follow(&self, mut list: &'a [Stmt], mut k: usize) -> Option<String> {
        let mut copies: BTreeMap<&str, String> = BTreeMap::new();
        for _ in 0..16 {
            let s = list.get(k)?;
            if let Some(value) = self.returned(s) {
                return Some(copies.get(value.as_str()).cloned().unwrap_or(value));
            }
            match &s.kind {
                Kind::Label(_) => k += 1,
                Kind::Goto(l) => (list, k) = *self.labels.get(l.as_str())?,
                _ => {
                    let (name, value) = set(s)?;
                    if !self.locals.contains(name) {
                        return None;
                    }
                    let value = match value {
                        Ex::Id(v) => copies.get(v.as_str()).cloned().unwrap_or_else(|| v.clone()),
                        Ex::Num(_) => {
                            let said = self.says(s);
                            said[said.find('=')? + 1..].trim_end_matches(';').trim().to_string()
                        }
                        _ => return None,
                    };
                    copies.insert(name, value);
                    k += 1;
                }
            }
        }
        None
    }

    /// The loop behind the guard `list[at]`, or None when it is none, or its two ways out don't return the same.
    fn read(&self, list: &'a [Stmt], at: usize) -> Option<Loop> {
        let guard = &list[at];
        let Kind::If(Ex::Bin(more, limit, zero), then, None) = &guard.kind else {
            return None;
        };
        if more != ">" || number(zero) != Some(0) {
            return None;
        }
        let result = self.follow(list, at + 1)?;
        // (what comes before the loop, the loop's statements, its test, the way out)
        let (inits, mut body, test, out): (&[Stmt], &'a [Stmt], &Ex, Option<String>);
        if let Some(Stmt { kind: Kind::Do(inside, until), .. }) = then.first() {
            (inits, body, test, out) = (&[], inside, until, self.follow(then, 1));
        } else {
            let top = then.iter().position(|s| matches!(s.kind, Kind::Label(_)))?;
            let Kind::Label(label) = &then[top].kind else {
                return None;
            };
            let back = |s: &Stmt| matches!(&s.kind, Kind::Goto(l) if l == label);
            let foot = then.iter().position(|s| matches!(&s.kind, Kind::If(_, t, None) if t.len() == 1 && back(&t[0])));
            if let Some(foot) = foot {
                let Kind::If(until, ..) = &then[foot].kind else {
                    return None;
                };
                (inits, body, test, out) = (&then[..top], then.get(top + 1..foot)?, until, self.follow(then, foot + 1));
            } else {
                let last = then.len().checked_sub(1)?;
                let Kind::If(until, leave, None) = &then.get(last.checked_sub(1)?)?.kind else {
                    return None;
                };
                if !back(&then[last]) || last < top + 2 {
                    return None;
                }
                (inits, body, test, out) = (&then[..top], &then[top + 1..last - 1], until, self.follow(leave, 0));
            }
            if let [Stmt { kind: Kind::Block(inside), .. }] = body {
                body = inside;
            }
            let mut found = Vec::new();
            gotos(body, false, &mut found);
            if found.iter().any(|(l, ..)| l == label) {
                return None;
            }
        }
        if out? != result {
            return None;
        }
        let leaves = matches!(then.last()?.kind, Kind::Goto(_)) && matches!(&then[then.len().checked_sub(2)?].kind, Kind::If(_, a, _) if self.follow(a, 0).is_some());
        let Ex::Bin(op, seen, bound) = test else {
            return None;
        };
        let wanted = if leaves && op == ">=" { ">=" } else { "<" };
        if op != wanted || plain(bound) != plain(limit) {
            return None;
        }
        let Ex::Id(counter) = seen.as_ref() else {
            return None;
        };
        // The foot: the counter's step, and the offsets' beside it.
        let mut end = body.len();
        let mut steps: Vec<(&str, i64)> = Vec::new();
        while end > 0 {
            let Some(one) = step(&body[end - 1]).filter(|(n, _)| !steps.iter().any(|(m, _)| m == n)) else {
                break;
            };
            // (a total the loop keeps, returned after it, is no offset)
            if one.0 != counter && (mentions(&result, one.0) || self.start(list, at, inits, one.0).is_none()) {
                break;
            }
            steps.push(one);
            end -= 1;
        }
        if !steps.contains(&(counter, 1)) {
            return None;
        }
        let mut removed: Vec<&Stmt> = Vec::new();
        for (name, _) in &steps {
            removed.push(self.start(list, at, inits, name)?);
        }
        let mut feet = BTreeSet::new();
        while end > 0 {
            let Kind::Label(l) = &body[end - 1].kind else {
                break;
            };
            feet.insert(l.as_str());
            end -= 1;
        }
        // (up to the foot, with a comment at the end of the last line)
        let to = body.get(end)?.start;
        let body = &body[..end];
        let from = body.first()?.start;
        let mut found = Vec::new();
        gotos(body, false, &mut found);
        let mut inside: Vec<(usize, usize, Vec<char>)> = Vec::new();
        for (l, s, nested) in found {
            if feet.contains(l) {
                if nested {
                    return None;
                }
                inside.push((s.start - from, s.end - from, cs("continue;")));
            } else if let Some(value) = self.labels.get(l).and_then(|&(list, k)| self.follow(list, k)) {
                inside.push((s.start - from, s.end - from, cs(&if value.is_empty() { "return;".to_string() } else { format!("return {value};") })));
            }
        }
        for t in lex(&self.text[from..to]) {
            if let Some((_, by)) = steps.iter().find(|(n, _)| *n == t.text && n != counter) {
                inside.push((t.start, t.end, cs(&format!("({counter} * {by})"))));
            }
        }
        inside.sort();
        let written: String = edit(&self.text[from..to], &inside).into_iter().collect();
        // Nothing in the body sets the counter or an offset again.
        let toks = lex(&cs(&written));
        let sets = |k: usize| {
            let next = toks.get(k + 1).map_or("", |t| t.text.as_str());
            let before = if k > 0 { toks[k - 1].text.as_str() } else { "" };
            matches!(next, "=" | "+=" | "-=" | "++" | "--" | "*=" | "|=" | "&=") || matches!(before, "++" | "--" | "&")
        };
        if (0..toks.len()).any(|k| toks[k].text == *counter && sets(k)) || steps.iter().any(|(n, _)| *n != counter && slice(self.text, from, to).split('\n').any(|l| l.contains(&format!("{n} =")))) {
            return None;
        }
        let limit_said = {
            let said = self.says(guard);
            let open = said.find('(')?;
            let close = open + said[open..].find("> 0)")?;
            said[open + 1..close].trim().to_string()
        };
        let line = self.text[..guard.start].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
        let indent: String = self.text[line..guard.start].iter().take_while(|c| c.is_whitespace()).collect();
        let mut text = String::new();
        for s in inits {
            if !removed.iter().any(|r| r.start == s.start) {
                text.push_str(&format!("{}\n{indent}", self.says(s)));
            }
        }
        text.push_str(&format!("for ({counter} = 0; {counter} < {limit_said}; {counter}++) {{\n{indent}    {}\n{indent}}}\n{indent}", written.trim_end()));
        text.push_str(&if result.is_empty() { "return;".to_string() } else { format!("return {result};") });
        // The jump or return after the guard goes; a label there may still have others coming to it (`swept`).
        let next = &list[at + 1];
        let end = if matches!(next.kind, Kind::Label(_)) || set(next).is_some() { guard.end } else { next.end };
        let mut replaced = vec![(guard.start, end, text)];
        for r in removed.iter().filter(|r| r.end <= guard.start) {
            replaced.push((r.start, r.end, String::new()));
        }
        Some(Loop { counter: counter.clone(), replaced })
    }

    /// `name = 0;` ahead of the loop, with only other plain sets between.
    fn start<'b>(&self, list: &'b [Stmt], at: usize, inits: &'b [Stmt], name: &str) -> Option<&'b Stmt> {
        for s in inits.iter().rev().chain(list[..at].iter().rev()) {
            let (n, value) = set(s)?;
            if n == name {
                return Some(s).filter(|_| number(value) == Some(0));
            }
            if !matches!(plain(value), Ex::Id(v) if v != name) && number(value).is_none() {
                return None;
            }
        }
        None
    }

    fn find(&self, list: &'a [Stmt]) -> Option<Loop> {
        for (k, s) in list.iter().enumerate() {
            let found = match &s.kind {
                Kind::If(_, a, b) => self.read(list, k).or_else(|| self.find(a)).or_else(|| b.as_ref().and_then(|b| self.find(b))),
                Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => self.find(a),
                _ => None,
            };
            if found.is_some() {
                return found;
            }
        }
        None
    }

    /// What can't be reached behind a `return` or `goto`, and labels nothing jumps to, as edits.
    fn swept(&self, list: &[Stmt], wanted: &BTreeSet<&str>, out: &mut Vec<(usize, usize, Vec<char>)>) {
        let mut dead = false;
        for s in list {
            let entry = match &s.kind {
                Kind::Label(l) => {
                    if !wanted.contains(l.as_str()) {
                        out.push((s.start, s.end, vec![]));
                        continue;
                    }
                    true
                }
                Kind::Other(inner) if inner.is_empty() => {
                    let said = self.says(s);
                    said.starts_with("case") || said.starts_with("default")
                }
                // (a label inside may be jumped to)
                Kind::If(..) | Kind::Do(..) | Kind::Block(_) | Kind::Other(_) => true,
                _ => false,
            };
            if entry {
                dead = false;
            }
            if dead {
                out.push((s.start, s.end, vec![]));
                continue;
            }
            match &s.kind {
                Kind::If(_, a, b) => {
                    self.swept(a, wanted, out);
                    if let Some(b) = b {
                        self.swept(b, wanted, out);
                    }
                }
                Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => self.swept(a, wanted, out),
                _ => {}
            }
            dead = matches!(s.kind, Kind::Goto(_)) || self.returned(s).is_some();
        }
    }
}

/// `make` over the parsed function of `source`; its edits applied, blank lines they leave taken out.
fn rewrite<T>(source: &[char], name: &[char], make: impl FnOnce(&Body, &[Stmt]) -> Option<(Vec<(usize, usize, Vec<char>)>, T)>) -> Option<(Vec<char>, T)> {
    let part = view(source, name)?;
    let (tree, _) = parse_body(&part.clean, part.opening, part.end)?;
    let text = &source[part.opening..part.end];
    let mut locals = BTreeSet::new();
    for s in &tree {
        let said = slice(text, s.start, s.end);
        if matches!(&s.kind, Kind::Other(inner) if inner.is_empty()) && !["return", "goto", "extern", "static"].iter().any(|w| said.starts_with(w)) {
            locals.extend(lex(&cs(&said)).into_iter().map(|t| t.text));
        }
    }
    let mut places = BTreeMap::new();
    labels(&tree, &mut places);
    let body = Body { text, labels: places, locals };
    let (mut edits, kept) = make(&body, &tree)?;
    for e in &mut edits {
        if e.2.is_empty() {
            // The whole line, when the statement has it to itself.
            let line = text[..e.0].iter().rposition(|&c| c == '\n').map_or(0, |k| k + 1);
            let end = text[e.1..].iter().position(|&c| c == '\n').map_or(e.1, |k| e.1 + k);
            if text[line..e.0].iter().chain(&text[e.1..end]).all(|c| c.is_whitespace()) && end < text.len() {
                (e.0, e.1) = (line, end + 1);
            }
        }
        e.0 += part.opening;
        e.1 += part.opening;
    }
    edits.sort();
    Some((edit(source, &edits), kept))
}

/// `V = -1; if (...) { ... } return V;` with V nowhere between and no jump out: the constant returned itself.
fn constants(body: &Body, list: &[Stmt], out: &mut Vec<(usize, usize, Vec<char>)>) {
    for (k, s) in list.iter().enumerate() {
        match &s.kind {
            Kind::If(_, a, b) => {
                constants(body, a, out);
                if let Some(b) = b {
                    constants(body, b, out);
                }
            }
            Kind::Block(a) | Kind::Do(a, _) | Kind::Other(a) => constants(body, a, out),
            _ => {}
        }
        let Some((name, _)) = body.returned(s).and_then(|v| Some((v, k.checked_sub(2)?))) else {
            continue;
        };
        let Some((given, value)) = set(&list[k - 2]) else {
            continue;
        };
        let between = &list[k - 1];
        let mut jumps = Vec::new();
        gotos(std::slice::from_ref(between), false, &mut jumps);
        if given == name && matches!(between.kind, Kind::If(..)) && number(value).is_some() && body.locals.contains(given) && jumps.is_empty() && !mentions(&body.says(between), given) {
            let said = body.says(&list[k - 2]);
            let Some(eq) = said.find('=') else {
                continue;
            };
            out.push((list[k - 2].start, list[k - 2].end, vec![]));
            out.push((s.start, s.end, cs(&format!("return {}", said[eq + 1..].trim()))));
        }
    }
}

/// The loops' counters as the first of them, when each lives only in its own loops: the names renamed, or None.
fn one_counter(source: &[char], name: &[char], counters: &[String]) -> Option<Vec<char>> {
    let first = counters.first()?;
    let others: BTreeSet<&String> = counters.iter().filter(|c| *c != first).collect();
    if others.is_empty() {
        return None;
    }
    rewrite(source, name, |body, tree| {
        let toks = lex(body.text);
        let mine = |t: &str| t == first || others.iter().any(|o| *o == t);
        // Each `for (c = 0; ...) {...}` over one of them, with where it ends.
        let mut spans: Vec<(&str, usize, usize)> = Vec::new();
        fn loops<'b>(list: &'b [Stmt], out: &mut Vec<&'b Stmt>) {
            for s in list {
                match &s.kind {
                    Kind::If(_, a, b) => {
                        loops(a, out);
                        if let Some(b) = b {
                            loops(b, out);
                        }
                    }
                    Kind::Block(a) | Kind::Do(a, _) => loops(a, out),
                    Kind::Other(a) => {
                        out.push(s);
                        loops(a, out);
                    }
                    _ => {}
                }
            }
        }
        let mut all = Vec::new();
        loops(tree, &mut all);
        for s in all {
            let head = lex(&body.text[s.start..s.end]);
            if head.len() > 4 && head[0].text == "for" && mine(&head[2].text) && head[3].text == "=" {
                spans.push((counters.iter().find(|c| **c == head[2].text)?.as_str(), s.start, s.end));
            }
        }
        let mut types: BTreeMap<&str, String> = BTreeMap::new();
        let mut edits = Vec::new();
        for t in toks.iter().filter(|t| mine(&t.text)) {
            if let Some(declared) = tree.iter().find(|s| s.start <= t.start && t.end <= s.end && matches!(&s.kind, Kind::Other(inner) if inner.is_empty())) {
                let said = lex(&cs(&body.says(declared)));
                // `s32 i_2;`, on its own
                if said.len() < 3 || said[said.len() - 2].text != t.text || said.iter().any(|w| w.text == "," || w.text == "=" || w.text == "return") {
                    return None;
                }
                types.insert(counters.iter().find(|c| **c == t.text)?, said[..said.len() - 2].iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
                if t.text != *first {
                    edits.push((declared.start, declared.end, vec![]));
                }
                continue;
            }
            // In a loop of its own, and in none of another's.
            let around: Vec<&str> = spans.iter().filter(|(_, a, b)| *a <= t.start && t.end <= *b).map(|(c, ..)| *c).collect();
            if around.is_empty() || around.iter().any(|c| *c != t.text) {
                return None;
            }
            if t.text != *first {
                edits.push((t.start, t.end, cs(first)));
            }
        }
        let kind = types.get(first.as_str())?;
        if types.len() != others.len() + 1 || types.values().any(|t| t != kind) {
            return None;
        }
        Some((edits, ()))
    }).map(|(text, _)| text)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let mut current = source.to_vec();
    let mut counters: Vec<String> = Vec::new();
    for _ in 0..LOOPS {
        let Some((next, counter)) = rewrite(&current, name, |body, tree| {
            let found = body.find(tree)?;
            Some((found.replaced.into_iter().map(|(a, b, t)| (a, b, cs(&t))).collect(), found.counter))
        }) else {
            break;
        };
        current = next;
        if !counters.contains(&counter) {
            counters.push(counter);
        }
    }
    if counters.is_empty() {
        return vec![];
    }
    let swept = rewrite(&current, name, |body, tree| {
        let mut found = Vec::new();
        gotos(tree, false, &mut found);
        let mut edits = Vec::new();
        body.swept(tree, &found.iter().map(|(l, ..)| *l).collect(), &mut edits);
        Some((edits, ()))
    });
    if let Some((text, _)) = swept {
        current = text;
    }
    let returned = rewrite(&current, name, |body, tree| {
        let mut edits = Vec::new();
        constants(body, tree, &mut edits);
        (!edits.is_empty()).then_some((edits, ()))
    });
    if let Some((text, _)) = returned {
        current = text;
    }
    let mut out = Vec::new();
    if let Some(shared) = one_counter(&current, name, &counters) {
        out.push((cs(FAMILY), shared));
    }
    out.push((cs(FAMILY), current));
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "returned_counted_loops.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ARMS: &str = "s32 f(Rows *p, u32 mode) {
    s32 i;
    s32 i_2;
    s32 i_3;
    s32 off;
    s32 v;
    s32 r;

    switch (mode) {
    case 0:
        i = 0;
        r = 0;
        if (p->n > 0) {
            off = 0;
loop_4:
            if (has(p, i) == 0) {
                v = -1;
                if (at(off + p->base) != 0) {
                    if (at(off) != 5) {
                        r += 1;
                        goto block_27;
                    }
                    goto block_59;
                }
                return v;
            }
block_27:
            i += 1;
            off += 4;
            if (i >= p->n) {
                return r;
            }
            goto loop_4;
        }
block_59:
        v = r;
        return v;
    case 1:
        i_2 = 0;
        r = 0;
        if (p->m > 0) {
            rows: {
                use(i_2); /* kept */
                i_2 += 1;
            }
            if (i_2 < p->m) goto rows;
            return r;
        }
        goto block_59;
    case 2:
        i_3 = 0;
        r = 0;
        if (p->m > 0) {
            do {
                r += use(i_3);
                i_3 += 1;
            } while (i_3 < p->m);
            return r;
        }
        goto block_59;
    default:
        return 0;
    }
}
";

    fn children(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn the_loops_of_every_arm_over_one_counter() {
        let out = children(ARMS);
        assert_eq!(out.len(), 2);
        let one = &out[0];
        assert_eq!(one.matches("for (i = 0; i < p->m; i++) {").count(), 2, "{one}");
        assert!(one.contains("for (i = 0; i < p->n; i++) {") && !one.contains("i_2") && !one.contains("i_3"), "{one}");
        assert!(!one.contains("goto") && !one.contains("block_") && !one.contains("loop_4") && !one.contains("rows"), "{one}");
        assert!(one.contains("at((i * 4) + p->base)") && one.contains("continue;") && one.contains("return -1;"), "{one}");
        assert!(one.contains("/* kept */") && one.contains("s32 i;") && !one.contains("v = "), "{one}");
        assert_eq!(one.matches("return r;").count(), 4, "{one}");
        assert!(out[1].contains("for (i_3 = 0; i_3 < p->m; i_3++) {") && out[1].contains("s32 i_3;"), "{}", out[1]);
    }

    #[test]
    fn a_counter_read_outside_its_loop_keeps_its_name() {
        let out = children(&ARMS.replace("    default:\n        return 0;", "    default:\n        return i_3;"));
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("return i_3;") && out[0].contains("i_2 < p->m"), "{}", out[0]);
    }

    #[test]
    fn a_label_others_still_jump_to_stays() {
        let out = children(&ARMS.replace("    default:\n        return 0;", "    default:\n        if (g(p)) {\n            goto block_59;\n        }\n        return 0;"));
        assert!(out[0].contains("block_59:\n        v = r;\n        return v;") && out[0].matches("goto").count() == 1, "{}", out[0]);
    }

    #[test]
    fn declines_what_is_no_such_loop() {
        // another value returned by the two ways out
        let other = ARMS.replace("            } while (i_3 < p->m);\n            return r;", "            } while (i_3 < p->m);\n            return 7;");
        assert!(children(&other).iter().all(|t| t.contains("do {")));
        // the counter stepped by two, or set in the body
        let two = ARMS.replace("i_3 += 1;", "i_3 += 2;");
        assert!(children(&two).iter().all(|t| t.contains("do {")));
        let sets = ARMS.replace("r += use(i_3);", "i_3 = use(i_3);");
        assert!(children(&sets).iter().all(|t| t.contains("do {")));
        // started from something else
        let from = ARMS.replace("i_3 = 0;", "i_3 = 1;");
        assert!(children(&from).iter().all(|t| t.contains("do {")));
        assert!(children("s32 f(s32 n) {\n    s32 i;\n    for (i = 0; i < n; i++) {\n        g(i);\n    }\n    return n;\n}\n").is_empty());
    }
}
