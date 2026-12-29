//! outline_inline_region: a run of statements whose only result is one local, written as a `static inline` helper that the
//! run's place calls. What only the run uses moves into the helper; what it shares with the rest is a parameter.
//!
//! ```text
//!                                     static inline s32 f_region1(Rect *r_p) { s32 i; ...return 1; ...return 0; }
//! found = 0;                          found = f_region1(&r);
//! for (i = 0; i < n; i++) { if (hit(i, r.x0)) { found = 1; break; } }
//! ```
//!
//! An inlined body has pseudo registers of its own, so its locals no longer share a register with the caller's, and a
//! `return` of a constant puts a flag in another register than the flag local had. GCC 2.x games write both as helpers.
//! Cases: a search loop's found flag (SN GCC 2.8.1, 970 -> 0), an exponential step inside a hyperbolic tangent with its
//! own temporaries (135 -> 0).
//!
//! Every child costs a compile, and nearly any function has runs that fit, so the target must show that a body was
//! inlined; without that nothing is offered. Two signs:
//! - a flag join: a test of a register whose constant is set on the path falling into it and set differently on another
//!   (`return 0;` at a helper's end; a flag local is cleared before the branches, not there). Offered: a run that only
//!   stores constants in an integer local, which the `if` right after it tests, the call standing in the `if`; and all
//!   such runs at once.
//! - a value join: a register other than the return register that gets a call's result on one path and a value of
//!   its own on a path jumping past that call (a helper's two `return`s). Offered: an `if` or loop run whose every path
//!   returns, one with a call and one without, with locals of its own, into a float local only for a float register.
//!
//! What keeps the meaning: the run has no `return`, `goto`, label or `break`/`continue` that leaves it. The result local
//! is never address-taken and is assigned on every path through the run before anything reads it. A local that nothing
//! outside the run names moves into the helper (in a loop, only when each pass assigns it before reading it). Every other
//! local the run names is passed: a scalar or pointer by value, only when the run never writes it and its address is
//! taken nowhere; an array or struct by address, so the helper reads and writes the same object. Globals, calls and their
//! order are as they were.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{close, finditer, group, re, span, Edit};
use super::{cs, escape, RustRepairMeta};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "outline_inline_region",
    families: &["outline_inline_region"],
    needs: &["source", "name", "asm"],
    order: 100,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "outline_inline_region";
/// Runs offered of each kind; with the child that takes every flag run at once, at most six a source.
const FLAGS: usize = 3;
const VALUES: usize = 2;
const SCALARS: &[&str] = &["u8", "s8", "u16", "s16", "u32", "s32", "u64", "s64", "f32", "f64", "char", "short", "int", "long", "float", "double", "size_t", "uintptr_t"];
const NOT_TYPES: &[&str] = &["return", "goto", "else", "case", "do", "break", "continue", "sizeof", "typedef", "if", "while", "for", "switch"];

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Debug)]
enum Kind {
    Simple,
    Block(Vec<Node>),
    If((usize, usize), Box<Node>, Option<Box<Node>>),
    While((usize, usize), Box<Node>),
    For(Box<Node>, (usize, usize), (usize, usize), Box<Node>),
    Do(Box<Node>, (usize, usize)),
    Switch((usize, usize), Box<Node>),
    Case,
    Label,
}

#[derive(Debug)]
struct Node {
    start: usize,
    end: usize,
    kind: Kind,
}

/// One instruction of a splat listing: its address, mnemonic and operands.
struct Ins<'a> {
    at: u32,
    op: &'a str,
    args: Vec<&'a str>,
}

fn listing(asm: &str) -> Vec<Ins<'_>> {
    asm.lines()
        .filter_map(|line| {
            let (comment, rest) = line.trim_start().strip_prefix("/*")?.split_once("*/")?;
            let at = u32::from_str_radix(comment.split_whitespace().nth(1)?, 16).ok()?;
            let rest = rest.trim();
            let (op, args) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            Some(Ins { at, op, args: args.split(',').map(str::trim).filter(|a| !a.is_empty()).collect() })
        })
        .collect()
}

/// The register an instruction puts a constant in, and the constant.
fn constant_load<'a>(i: &Ins<'a>) -> Option<(&'a str, i64)> {
    let number = |t: &str| {
        let (sign, t) = t.strip_prefix('-').map_or((1, t), |t| (-1, t));
        let v = t.strip_prefix("0x").map_or_else(|| t.parse().ok(), |h| i64::from_str_radix(h, 16).ok())?;
        Some(sign * v)
    };
    match (i.op, i.args.as_slice()) {
        ("move", [r, "$zero"]) | ("addu" | "or" | "daddu", [r, "$zero", "$zero"]) => Some((r, 0)),
        ("li", [r, v]) | ("addiu" | "ori", [r, "$zero", v]) => Some((r, number(v)?)),
        _ => None,
    }
}

/// Where a jump or branch goes, read from its label's name.
fn target(i: &Ins) -> Option<u32> {
    if !(i.op == "j" || i.op.starts_with('b') && i.op != "break") {
        return None;
    }
    let last = i.args.last()?;
    let hex = [".L", "func_"].iter().find_map(|p| last.strip_prefix(p))?;
    u32::from_str_radix(hex.get(..8)?, 16).ok()
}

/// What the target shows of inlined bodies: the flag joins, and whether a value join takes a float or another register.
#[derive(Debug, Default, PartialEq)]
struct Evidence {
    flags: usize,
    float: bool,
    integer: bool,
}

fn evidence(asm: &str) -> Evidence {
    let code = listing(asm);
    let at: HashMap<u32, usize> = code.iter().enumerate().map(|(k, i)| (i.at, k)).collect();
    let mut into: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (k, i) in code.iter().enumerate() {
        if let Some(&to) = target(i).and_then(|t| at.get(&t)) {
            into.entry(to).or_default().push(k);
        }
    }
    let mut out = Evidence::default();
    for (&k, sources) in &into {
        // The join must also be fallen into.
        if k < 2 || matches!(code[k - 2].op, "j" | "jr" | "b") {
            continue;
        }
        let (join, previous) = (&code[k], &code[k - 1]);
        if matches!(join.op, "beqz" | "bnez" | "beqzl" | "bnezl") {
            if let Some((r, value)) = constant_load(previous).filter(|&(r, _)| join.args.first() == Some(&r)) {
                if code.iter().filter_map(constant_load).any(|(q, other)| q == r && other != value) {
                    out.flags += 1;
                }
            }
        }
        let returned = |r: &str| matches!(r, "$v0" | "$fv0" | "$f0");
        let moved = match (previous.op, previous.args.as_slice()) {
            ("move" | "mov.s" | "mov.d", [r, from]) | ("addu", [r, from, "$zero"]) if returned(from) && !returned(r) => *r,
            _ => continue,
        };
        if !code[k.saturating_sub(4)..k - 1].iter().any(|i| i.op == "jal") {
            continue;
        }
        let sets = |i: &Ins| i.args.first() == Some(&moved) && !i.op.starts_with(['s', 'b', 'j']) && !i.op.starts_with("c.");
        let other = sources.iter().any(|&j| matches!(code[j].op, "j" | "b") && (j.checked_sub(1).is_some_and(|p| sets(&code[p])) || code.get(j + 1).is_some_and(sets)));
        if other {
            if moved.starts_with("$f") && moved != "$fp" {
                out.float = true;
            } else {
                out.integer = true;
            }
        }
    }
    out
}

fn skip(c: &[char], mut at: usize, stop: usize) -> usize {
    while at < stop && c[at].is_whitespace() {
        at += 1;
    }
    at
}

fn word_at(c: &[char], at: usize) -> String {
    c[at..].iter().take_while(|ch| ch.is_alphanumeric() || **ch == '_').collect()
}

/// The statement at `at`.
fn statement(c: &[char], at: usize, stop: usize) -> Option<Node> {
    let at = skip(c, at, stop);
    if at >= stop {
        return None;
    }
    if c[at] == '{' {
        let end = close(c, at, '{', '}')?;
        return Some(Node { start: at, end, kind: Kind::Block(statements(c, at + 1, end - 1)?) });
    }
    let word = word_at(c, at);
    let paren = |from: usize| -> Option<(usize, usize)> {
        let open = skip(c, from, stop);
        (open < stop && c[open] == '(').then_some(())?;
        Some((open + 1, close(c, open, '(', ')')?))
    };
    match word.as_str() {
        "if" => {
            let (a, b) = paren(at + 2)?;
            let then = statement(c, b, stop)?;
            let next = skip(c, then.end, stop);
            if next < stop && word_at(c, next) == "else" {
                let other = statement(c, next + 4, stop)?;
                let end = other.end;
                return Some(Node { start: at, end, kind: Kind::If((a, b - 1), Box::new(then), Some(Box::new(other))) });
            }
            let end = then.end;
            Some(Node { start: at, end, kind: Kind::If((a, b - 1), Box::new(then), None) })
        }
        "while" | "switch" => {
            let (a, b) = paren(at + word.len())?;
            let body = statement(c, b, stop)?;
            let end = body.end;
            let kind = if word == "while" { Kind::While((a, b - 1), Box::new(body)) } else { Kind::Switch((a, b - 1), Box::new(body)) };
            Some(Node { start: at, end, kind })
        }
        "for" => {
            let (a, b) = paren(at + 3)?;
            let mut depth = 0;
            let mut semis = vec![];
            for i in a..b - 1 {
                match c[i] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    ';' if depth == 0 => semis.push(i),
                    _ => {}
                }
            }
            (semis.len() == 2).then_some(())?;
            let init = Node { start: a, end: semis[0] + 1, kind: Kind::Simple };
            let body = statement(c, b, stop)?;
            let end = body.end;
            Some(Node { start: at, end, kind: Kind::For(Box::new(init), (semis[0] + 1, semis[1]), (semis[1] + 1, b - 1), Box::new(body)) })
        }
        "do" => {
            let body = statement(c, at + 2, stop)?;
            let next = skip(c, body.end, stop);
            (word_at(c, next) == "while").then_some(())?;
            let (a, b) = paren(next + 5)?;
            let semi = skip(c, b, stop);
            (semi < stop && c[semi] == ';').then_some(())?;
            Some(Node { start: at, end: semi + 1, kind: Kind::Do(Box::new(body), (a, b - 1)) })
        }
        "case" | "default" => {
            let colon = (at..stop).find(|&i| c[i] == ':')?;
            Some(Node { start: at, end: colon + 1, kind: Kind::Case })
        }
        _ => {
            let after = skip(c, at + word.len(), stop);
            if !word.is_empty() && after < stop && c[after] == ':' && c.get(after + 1) != Some(&':') {
                return Some(Node { start: at, end: after + 1, kind: Kind::Label });
            }
            let mut depth = 0;
            for i in at..stop {
                match c[i] {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ';' if depth == 0 => return Some(Node { start: at, end: i + 1, kind: Kind::Simple }),
                    _ => {}
                }
            }
            None
        }
    }
}

fn statements(c: &[char], mut at: usize, stop: usize) -> Option<Vec<Node>> {
    let mut out = vec![];
    while skip(c, at, stop) < stop {
        let node = statement(c, at, stop)?;
        at = node.end;
        out.push(node);
    }
    Some(out)
}

fn children(n: &Node) -> Vec<&Node> {
    match &n.kind {
        Kind::Block(v) => v.iter().collect(),
        Kind::If(_, a, b) => std::iter::once(&**a).chain(b.iter().map(|b| &**b)).collect(),
        Kind::While(_, b) | Kind::Switch(_, b) | Kind::Do(b, _) => vec![b],
        Kind::For(i, _, _, b) => vec![i, b],
        _ => vec![],
    }
}

#[derive(Clone, Debug)]
struct Local {
    /// The type as written, with its stars.
    ty: String,
    pointer: bool,
    array: usize,
    /// The declaring statement and whether it declares this name alone and without a value.
    at: (usize, usize),
    alone: bool,
    value: bool,
    count: usize,
    parameter: bool,
    fixed: bool,
}

impl Local {
    fn scalar(&self) -> bool {
        self.array == 0 && (self.pointer || self.ty.split_whitespace().all(|w| SCALARS.contains(&w) || matches!(w, "unsigned" | "signed" | "const")))
    }
}

/// The names a declaration statement declares; empty when it is no declaration.
fn declared(text: &str, at: (usize, usize), parameter: bool) -> Vec<(String, Local)> {
    let head = re(r"^\s*((?:(?:const|volatile|unsigned|signed|struct|union|static|register|enum|long|short)\s+)*)([A-Za-z_]\w*)(?=[\s*])");
    let chars = cs(text);
    let Some(m) = head.match_at(&chars, 0) else { return vec![] };
    let quals = st(group(&chars, &m, 1));
    let base = st(group(&chars, &m, 2));
    if NOT_TYPES.contains(&base.as_str()) {
        return vec![];
    }
    let rest = st(&chars[m[1].unwrap()..]);
    let rest = rest.trim().trim_end_matches(';');
    let mut parts = vec![String::new()];
    let mut depth = 0;
    for ch in rest.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' | ']' | '}' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        parts.last_mut().unwrap().push(ch);
    }
    let one = re(&format!(r"^\s*((?:\*\s*(?:const\s+)?)*)\s*({IDENT})\s*((?:\[[^\]]*\]\s*)*)(=(?!=)[\s\S]*)?$"));
    let alone = parts.len() == 1;
    let mut out = vec![];
    for part in &parts {
        let part = cs(part);
        let Some(m) = one.match_at(&part, 0) else { return vec![] };
        let stars: String = st(group(&part, &m, 1)).chars().filter(|&c| c == '*').collect();
        let array = st(group(&part, &m, 3)).matches('[').count();
        let ty = format!("{}{}{}{}", quals.replace("static ", "").replace("register ", ""), base, if stars.is_empty() { "" } else { " " }, stars);
        out.push((
            st(group(&part, &m, 2)),
            Local { ty, pointer: !stars.is_empty(), array, at, alone, value: m[8].is_some(), count: 1, parameter, fixed: quals.contains("static") || quals.contains("volatile") },
        ));
    }
    out
}

fn locals_of(c: &[char], node: &Node, out: &mut BTreeMap<String, Local>) {
    if let Kind::Simple = node.kind {
        for (name, local) in declared(&st(&c[node.start..node.end]), (node.start, node.end), false) {
            let count = out.get(&name).map_or(0, |l| l.count);
            out.insert(name, Local { count: count + 1, ..local });
        }
    }
    for child in children(node) {
        locals_of(c, child, out);
    }
}

/// How one mention of a name uses it.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Use {
    Read,
    Write,
    Both,
    Address,
}

fn mentions(c: &[char], name: &str, from: usize, to: usize) -> Vec<(usize, Use)> {
    // One scan a name: the runs of a long function ask about each name thousands of times. `variants` empties it.
    let all = SCANS.with(|scans| {
        let known = scans.borrow().get(name).cloned();
        known.unwrap_or_else(|| {
            let found = Rc::new(scan(c, name));
            scans.borrow_mut().insert(name.to_string(), found.clone());
            found
        })
    });
    let first = all.partition_point(|m| m.0 < from);
    all[first..].iter().take_while(|m| m.0 < to).copied().collect()
}

thread_local! {
    static SCANS: RefCell<HashMap<String, Rc<Vec<(usize, Use)>>>> = RefCell::new(HashMap::new());
}

fn scan(c: &[char], name: &str) -> Vec<(usize, Use)> {
    let pattern = re(&format!(r"(?<![\w.])(?<!->){}\b", st(&escape(&cs(name)))));
    let mut out = vec![];
    for m in finditer(&pattern, c, 0, c.len()) {
        let (s, e) = span(&m, 0);
        let before: String = st(&c[s.saturating_sub(40)..s]);
        let before = before.trim_end();
        let after: String = st(&c[e..(e + 40).min(c.len())]);
        let after = after.trim_start();
        let unary = |b: &str| {
            let rest = b[..b.len() - 1].trim_end();
            !rest.ends_with(|ch: char| ch.is_alphanumeric() || ch == '_' || ch == ']' || ch == ')' || ch == '&')
                // `(s32 *)&x`: the `)` closes a cast.
                || re(r"\(\s*(?:const\s+|volatile\s+|struct\s+|unsigned\s+)*\w+\s*\**\s*\)$").search(&cs(rest), 0).is_some()
        };
        let assigns = after.starts_with('=') && !after.starts_with("==")
            || ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| after.starts_with(op));
        // `*p = v` writes what `p` points at and only reads `p`.
        let assigns = assigns && !(before.ends_with('*') && unary(before));
        let steps = after.starts_with("++") || after.starts_with("--") || before.ends_with("++") || before.ends_with("--");
        let used = if before.ends_with('&') && !before.ends_with("&&") && unary(before) {
            Use::Address
        } else if steps || (assigns && !after.starts_with('=')) {
            Use::Both
        } else if assigns {
            Use::Write
        } else {
            Use::Read
        };
        out.push((s, used));
    }
    out
}

/// Whether `name` is assigned after `node` when it was `done` before; `None` when something reads it unassigned.
/// `out_param`: `&name` counts as assigning it.
fn assigns(c: &[char], node: &Node, name: &str, done: bool, out_param: bool) -> Option<bool> {
    let read = |a: usize, b: usize, done: bool| -> Option<bool> {
        let found = mentions(c, name, a, b);
        if done || found.is_empty() {
            return Some(done);
        }
        (out_param && found.iter().all(|&(_, u)| u == Use::Address)).then_some(true)
    };
    match &node.kind {
        Kind::Simple => {
            let found = mentions(c, name, node.start, node.end);
            let at = skip(c, node.start, node.end);
            match found.first() {
                Some(&(first, Use::Write)) if first == at && found.len() == 1 => Some(true),
                _ => read(node.start, node.end, done),
            }
        }
        Kind::Block(v) => v.iter().try_fold(done, |d, n| assigns(c, n, name, d, out_param)),
        Kind::If(cond, then, other) => {
            let d = read(cond.0, cond.1, done)?;
            let a = assigns(c, then, name, d, out_param)?;
            let b = match other {
                Some(o) => assigns(c, o, name, d, out_param)?,
                None => d,
            };
            Some(a && b)
        }
        Kind::While(cond, body) => {
            let d = read(cond.0, cond.1, done)?;
            assigns(c, body, name, d, out_param)?;
            Some(d)
        }
        Kind::For(init, cond, step, body) => {
            let d = assigns(c, init, name, done, out_param)?;
            let d = read(cond.0, cond.1, d)?;
            let after = assigns(c, body, name, d, out_param)?;
            read(step.0, step.1, after)?;
            Some(d)
        }
        Kind::Do(body, cond) => {
            let after = assigns(c, body, name, done, out_param)?;
            let after = if leaves(c, body, true, false) { done } else { after };
            read(cond.0, cond.1, after)?;
            Some(after)
        }
        Kind::Switch(cond, body) => {
            let d = read(cond.0, cond.1, done)?;
            let Kind::Block(v) = &body.kind else { return None };
            let mut now = d;
            for n in v {
                now = if matches!(n.kind, Kind::Case) { d } else { assigns(c, n, name, now, out_param)? };
            }
            Some(d)
        }
        Kind::Case | Kind::Label => Some(done),
    }
}

/// Whether a `break` or `continue` in `node` leaves it (`lp`: inside a loop of `node`; `sw`: inside a switch).
fn leaves(c: &[char], node: &Node, breaks: bool, sw: bool) -> bool {
    match &node.kind {
        Kind::Simple => {
            let word = word_at(c, skip(c, node.start, node.end));
            (word == "break" && breaks) || (word == "continue" && (breaks || sw))
        }
        Kind::While(_, b) | Kind::Do(b, _) | Kind::For(_, _, _, b) => leaves(c, b, false, false),
        Kind::Switch(_, b) => leaves(c, b, false, breaks || sw),
        _ => children(node).into_iter().any(|n| leaves(c, n, breaks, sw)),
    }
}

/// A `return`, `goto`, label or a `case` of a switch outside `node`.
fn jumps(c: &[char], node: &Node, switched: bool) -> bool {
    match &node.kind {
        Kind::Simple => matches!(word_at(c, skip(c, node.start, node.end)).as_str(), "return" | "goto"),
        Kind::Label => true,
        Kind::Case => !switched,
        Kind::Switch(_, b) => jumps(c, b, true),
        _ => children(node).into_iter().any(|n| jumps(c, n, switched)),
    }
}

fn branching(node: &Node) -> u8 {
    let own = match node.kind {
        Kind::While(..) | Kind::For(..) | Kind::Do(..) | Kind::Switch(..) => 2,
        Kind::If(..) => 1,
        _ => 0,
    };
    children(node).into_iter().map(branching).fold(own, u8::max)
}

/// Every block with its statements, and whether a loop holds it.
fn blocks<'a>(node: &'a Node, looped: bool, out: &mut Vec<(&'a [Node], bool)>) {
    if let Kind::Block(v) = &node.kind {
        out.push((v, looped));
    }
    let looped = looped || matches!(node.kind, Kind::While(..) | Kind::For(..) | Kind::Do(..));
    for child in children(node) {
        blocks(child, looped, out);
    }
}

struct Plan {
    result: String,
    /// Names passed, in the order the run first mentions them.
    passed: Vec<String>,
    /// Locals that move into the helper.
    moved: Vec<String>,
}

fn plan(c: &[char], body: (usize, usize), locals: &BTreeMap<String, Local>, run: &[Node], looped: bool, result: &str) -> Option<Plan> {
    let (from, to) = (run[0].start, run[run.len() - 1].end);
    if run.iter().any(|n| jumps(c, n, false) || leaves(c, n, true, false)) {
        return None;
    }
    if !run.iter().try_fold(false, |d, n| assigns(c, n, result, d, false))? {
        return None;
    }
    let mut first: Vec<(usize, String)> = vec![];
    let mut moved = vec![];
    for (name, local) in locals {
        let inside = mentions(c, name, from, to);
        if name == result || inside.is_empty() {
            continue;
        }
        if local.fixed {
            return None;
        }
        if local.count > 1 {
            // Each declaration in the run: a name of the run's own blocks.
            let all = mentions(c, name, body.0, body.1);
            if all.iter().any(|&(at, _)| at < from || at >= to) {
                return None;
            }
            continue;
        }
        if !local.parameter && local.at.0 >= from && local.at.1 <= to {
            // A declaration among the run's own statements would take the name from what follows.
            if mentions(c, name, to, body.1).is_empty() {
                continue;
            }
            return None;
        }
        let outside = mentions(c, name, body.0, body.1).into_iter().any(|(at, _)| (at < from || at >= to) && !(at >= local.at.0 && at < local.at.1));
        if !outside && !local.parameter {
            if local.value || (looped && !run.iter().try_fold(false, |d, n| assigns(c, n, name, d, local.array == 0)).is_some()) {
                return None;
            }
            moved.push(name.clone());
            continue;
        }
        if local.array > 1 || (local.array == 1 && (st(&c[from..to]).contains("sizeof") || inside.iter().any(|&(at, u)| u == Use::Address && c.get(skip(c, at + name.chars().count(), to)) != Some(&'[')))) {
            return None;
        }
        if local.scalar() {
            if inside.iter().any(|&(_, u)| u != Use::Read) || mentions(c, name, body.0, body.1).iter().any(|&(_, u)| u == Use::Address) {
                return None;
            }
        }
        first.push((inside[0].0, name.clone()));
    }
    first.sort();
    Some(Plan { result: result.to_string(), passed: first.into_iter().map(|x| x.1).collect(), moved })
}

fn constant(text: &str) -> bool {
    re(r"^\s*(?:NULL|-?\s*(?:0[xX][0-9a-fA-F]+|[0-9]+(?:\.[0-9]*)?)[uUlLfF]*)\s*$").search(&cs(text), 0).is_some()
}

/// The value `node` gives `result` when it is `result = value;`.
fn set_of(c: &[char], node: &Node, result: &str) -> Option<(usize, usize)> {
    if !matches!(node.kind, Kind::Simple) {
        return None;
    }
    let at = skip(c, node.start, node.end);
    if word_at(c, at) != result {
        return None;
    }
    let eq = skip(c, at + result.chars().count(), node.end);
    (c[eq] == '=' && c[eq + 1] != '=').then_some((eq + 1, node.end - 1))
}

/// A statement span that becomes `return <value>;`, and where its value is.
type Return = (usize, usize, usize, usize);

/// The writes in tail position of `list` as returns. `fallback`: a value follows the run, so a loop's
/// `result = k; break;` may return `k`.
fn returns(c: &[char], list: &[&Node], result: &str, fallback: bool, out: &mut Vec<Return>) {
    let Some(last) = list.last() else { return };
    if let Some((a, b)) = set_of(c, last, result) {
        out.push((last.start, last.end, a, b));
        return;
    }
    match &last.kind {
        Kind::Block(v) => returns(c, &v.iter().collect::<Vec<_>>(), result, fallback, out),
        Kind::If(_, then, other) => {
            returns(c, &[then], result, fallback, out);
            if let Some(o) = other {
                returns(c, &[o], result, fallback, out);
            }
        }
        Kind::While(_, b) | Kind::Do(b, _) | Kind::For(_, _, _, b) if fallback => breaks(c, b, result, out),
        _ => {}
    }
}

/// `result = k; break;` in a loop's body (not in a loop or switch inside it).
fn breaks(c: &[char], node: &Node, result: &str, out: &mut Vec<Return>) {
    if let Kind::Block(v) = &node.kind {
        for pair in v.windows(2) {
            let word = word_at(c, skip(c, pair[1].start, pair[1].end));
            if let Some((a, b)) = set_of(c, &pair[0], result).filter(|_| word == "break") {
                out.push((pair[0].start, pair[1].end, a, b));
            }
        }
    }
    if matches!(node.kind, Kind::Block(_) | Kind::If(..)) {
        children(node).into_iter().for_each(|x| breaks(c, x, result, out));
    }
}

/// The helper's statements, spelled two ways: every write of the result as a `return`, when nothing reads it and every
/// write ends a path, and the result as a local the helper returns.
fn bodies(source: &[char], c: &[char], run: &[Node], result: &str, ty: &str, respelled: &[Edit]) -> Vec<String> {
    let (from, to) = (run[0].start, run[run.len() - 1].end);
    let spell = |a: usize, b: usize, edits: &[Edit]| -> String {
        let inner: Vec<Edit> = edits.iter().filter(|e| e.0 >= a && e.1 <= b).map(|(x, y, t)| (x - a, y - a, t.clone())).collect();
        st(&edit(&source[a..b], &inner)).trim().to_string()
    };
    let mut out = vec![];
    let found = mentions(c, result, from, to);
    if found.iter().all(|&(_, u)| u == Use::Write) {
        let start = set_of(c, &run[0], result).filter(|&(a, b)| found.len() > 1 && constant(&st(&c[a..b])));
        let rest: Vec<&Node> = run.iter().skip(start.is_some() as usize).collect();
        let mut ends = vec![];
        returns(c, &rest, result, start.is_some(), &mut ends);
        if !ends.is_empty() && ends.len() == found.len() - start.is_some() as usize {
            let mut edits: Vec<Edit> = ends.iter().map(|&(s, e, a, b)| (s, e, cs(&format!("return {};", spell(a, b, respelled))))).collect();
            edits.extend(respelled.iter().filter(|x| !ends.iter().any(|&(s, e, _, _)| x.0 >= s && x.1 <= e)).cloned());
            if start.is_some() {
                edits.push((run[0].start, run[0].end, vec![]));
            }
            let tail = start.map_or(String::new(), |(a, b)| format!("\n    return {};", spell(a, b, &[])));
            out.push(format!("    {}{tail}\n", spell(from, to, &edits)));
        }
    }
    out.push(format!("    {ty} {result};\n    {}\n    return {result};\n", spell(from, to, respelled)));
    out
}

/// Every read of `name` outside `skipped` follows a plain write of it in a block that holds the read.
fn rewritten_before_reads(c: &[char], tree: &Node, name: &str, skipped: &[(usize, usize)]) -> bool {
    let mut found = vec![];
    blocks(tree, false, &mut found);
    mentions(c, name, tree.start, tree.end).into_iter().all(|(at, used)| {
        used == Use::Write
            || skipped.iter().any(|&(a, b)| at >= a && at < b)
            || found.iter().any(|(list, _)| {
                let Some(here) = list.iter().position(|n| at >= n.start && at < n.end) else { return false };
                list[..here].iter().any(|n| !skipped.contains(&(n.start, n.end)) && set_of(c, n, name).is_some())
            })
    })
}

/// An expression that only reads.
fn pure(text: &str) -> bool {
    !re(r"[A-Za-z_]\w*\s*\(|\+\+|--|(?<![=<>!])=(?!=)|(?:<<|>>)=|\]\s*\(|\)\s*\((?=\s*\))").search(&cs(text), 0).is_some()
}

/// Where the run's result is only tested by the `if` right after it (or returned there): the call can stand there.
fn test_place(c: &[char], body: (usize, usize), list: &[Node], last: usize, run: (usize, usize), result: &str, declaration: (usize, usize)) -> Option<usize> {
    let next = list.get(last + 1)?;
    let outside: Vec<usize> = mentions(c, result, body.0, body.1)
        .into_iter()
        .map(|m| m.0)
        .filter(|&at| !(at >= run.0 && at < run.1) && !(at >= declaration.0 && at < declaration.1))
        .collect();
    let [only] = outside[..] else { return None };
    let text = st(&c[next.start..next.end]);
    let first = re(&format!(r"^(?:if\s*\(\s*!?\s*|return\s+!?\s*){result}\b"));
    let m = first.match_at(&cs(&text), 0)?;
    (next.start + m[1].unwrap() == only + result.chars().count()).then_some(only)
}

/// Which sign of an inlined body a run answers.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    Flag,
    Value,
}

/// The `return` statements of a helper's body: whether one returns a call and one something else.
fn two_kinds_of_return(body: &str) -> bool {
    let call = re(r"[A-Za-z_]\w*\s*\(");
    let kinds: BTreeSet<bool> = body
        .split("return ")
        .skip(1)
        .map(|r| {
            let value = r.split(';').next().unwrap_or("");
            // A dereferenced cast is no call: `*(f64 *)0x1000`.
            call.search(&cs(value), 0).is_some()
        })
        .collect();
    kinds.len() == 2
}

/// One child per run that answers `sign`, for one result local each, the shortest run first.
fn sites(source: &[char], name: &[char], sign: Sign, seen_evidence: &Evidence, limit: usize) -> Vec<Text> {
    let Some(part) = view(source, name) else { return vec![] };
    let c = &part.clean;
    SCANS.with(|scans| scans.borrow_mut().clear());
    let (open, end) = (part.opening, part.end);
    let Some(tree) = statement(c, open, end) else { return vec![] };
    // The signature: back from the body to the end of what comes before it.
    let close_paren = (0..open).rev().find(|&i| c[i] == ')');
    let Some(close_paren) = close_paren else { return vec![] };
    let mut depth = 0;
    let mut params_open = None;
    for i in (0..=close_paren).rev() {
        match c[i] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    params_open = Some(i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(params_open) = params_open else { return vec![] };
    let mut head = (0..params_open).rev().find(|&i| matches!(c[i], ';' | '}')).map_or(0, |i| i + 1);
    // Past preprocessor lines and blank lines.
    while head < params_open {
        let next = skip(c, head, params_open);
        if c[next] == '#' {
            head = (next..params_open).find(|&i| c[i] == '\n').map_or(params_open, |i| i + 1);
        } else {
            head = next;
            break;
        }
    }
    let mut locals = BTreeMap::new();
    for p in st(&c[params_open + 1..close_paren]).split(',') {
        for (n, l) in declared(p, (params_open, close_paren), true) {
            locals.insert(n, l);
        }
    }
    locals_of(c, &tree, &mut locals);
    // A declarator this module does not read would leave its name to mean a global in the helper.
    let pointer = re(r"(?:^|[;{}(,])\s*(?!return\b)(?!else\b)[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]+\(\s*\*+\s*[A-Za-z_]");
    if pointer.search(&c[head..end], 0).is_some() {
        return vec![];
    }
    // The next free name: a second run of the same function gets a second helper.
    let text = st(c);
    let Some(helper) = (1..10).map(|n| format!("{}_region{n}", st(name))).find(|h| !text.contains(h.as_str())) else { return vec![] };
    let body = (open + 1, end - 1);
    let mut found = vec![];
    blocks(&tree, false, &mut found);
    // (branching, statements, order) -> the run and its plan.
    let mut plans: Vec<(u8, usize, usize, &[Node], Plan, &[Node], usize, bool)> = vec![];
    let mut seen = BTreeSet::new();
    for (list, looped) in found {
        let first_code = list.iter().position(|n| !matches!(n.kind, Kind::Simple) || declared(&st(&c[n.start..n.end]), (0, 0), false).is_empty()).unwrap_or(list.len());
        for (result, local) in &locals {
            if local.parameter || local.count > 1 || local.fixed || !local.scalar() || mentions(c, result, body.0, body.1).iter().any(|&(_, u)| u == Use::Address) {
                continue;
            }
            let writers: Vec<usize> = (first_code..list.len())
                .filter(|&i| mentions(c, result, list[i].start, list[i].end).iter().any(|&(_, u)| matches!(u, Use::Write | Use::Both)))
                .collect();
            for &last in writers.iter().take(4) {
                let at_start = |s: usize| {
                    let run = &list[s..=last];
                    let weight = run.iter().map(branching).max().unwrap_or(0);
                    if weight == 0 && run.len() < 3 {
                        return None;
                    }
                    plan(c, body, &locals, run, looped, result).map(|p| (weight, run.len(), run, p))
                };
                // The longest and the shortest run that ends here.
                let longest = (first_code..=last).find_map(at_start);
                let shortest = (first_code..=last).rev().find_map(at_start);
                for (weight, len, run, p) in longest.into_iter().chain(shortest) {
                    if seen.insert((run[0].start, run[len - 1].end, p.result.clone())) {
                        plans.push((weight, len, plans.len(), run, p, list, last, looped));
                    }
                }
            }
        }
    }
    match sign {
        // The test's own run: the shortest one, in the order the source has them.
        Sign::Flag => plans.sort_by_key(|p| (p.3[0].start, p.1, p.2)),
        // The shortest body first, and of those the one with the most of its own.
        Sign::Value => plans.sort_by_key(|p| (p.1, usize::MAX - p.4.moved.len(), p.2)),
    }
    let mut out: Vec<Text> = vec![];
    let mut taken = BTreeSet::new();
    for (weight, _, _, run, plan, list, last, looped) in plans {
        if out.len() >= limit {
            break;
        }
        if taken.contains(&plan.result) {
            continue;
        }
        let (from, to) = (run[0].start, run[run.len() - 1].end);
        let mut params = vec![];
        let mut args = vec![];
        let mut extra: Vec<Edit> = vec![];
        for n in &plan.passed {
            let local = &locals[n];
            if local.scalar() {
                params.push(format!("{} {n}", local.ty));
                args.push(n.clone());
            } else if local.array == 1 {
                params.push(format!("{} *{n}", local.ty));
                args.push(n.clone());
            } else {
                let p = format!("{n}_p");
                params.push(format!("{} *{p}", local.ty));
                args.push(format!("&{n}"));
                for (at, used) in mentions(c, n, from, to) {
                    let stop = at + n.chars().count();
                    let next = skip(c, stop, to);
                    if used == Use::Address && c.get(next).is_some_and(|&ch| ch != '.' && ch != '[') {
                        let amp = (from..at).rev().find(|&i| c[i] == '&').unwrap_or(at);
                        extra.push((amp, stop, cs(&p)));
                    } else if c.get(next) == Some(&'.') {
                        extra.push((at, next + 1, cs(&format!("{p}->"))));
                    } else {
                        extra.push((at, stop, cs(&format!("(*{p})"))));
                    }
                }
            }
        }
        extra.sort();
        let ty = locals[&plan.result].ty.clone();
        let mut moved = String::new();
        let mut drop: Vec<Edit> = vec![];
        // In the order they were declared: it numbers their registers.
        let mut order: Vec<&String> = plan.moved.iter().collect();
        order.sort_by_key(|n| locals[*n].at);
        for n in order {
            let local = &locals[n];
            let text = st(&source[local.at.0..local.at.1]);
            if local.alone {
                moved.push_str(&format!("    {}\n", text.trim()));
                let mut a = local.at.0;
                while a > 0 && matches!(source[a - 1], ' ' | '\t') {
                    a -= 1;
                }
                let b = local.at.1 + (source.get(local.at.1) == Some(&'\n')) as usize;
                drop.push((a, b, vec![]));
            } else if local.array == 0 {
                moved.push_str(&format!("    {} {n};\n", local.ty));
            } else {
                moved.clear();
                drop.clear();
                break;
            }
        }
        if plan.moved.iter().any(|n| !locals[n].alone && locals[n].array != 0) {
            continue;
        }
        let result = plan.result.as_str();
        // The value set just before the run for it alone is the argument itself.
        let mut folded: Option<(usize, usize, usize, String)> = None;
        let at = last + 1 - run.len();
        if let Some(before) = at.checked_sub(1).map(|i| &list[i]).filter(|_| !looped) {
            for (i, n) in plan.passed.iter().enumerate() {
                if let Some((a, b)) = set_of(c, before, n).filter(|_| locals[n].scalar() && !locals[n].parameter) {
                    let value = st(&source[a..b]).trim().to_string();
                    if pure(&value) && mentions(c, n, a, b).is_empty() && rewritten_before_reads(c, &tree, n, &[(from, to), locals[n].at, (before.start, before.end)]) {
                        folded = Some((before.start, before.end, i, value));
                    }
                }
            }
        }
        let tested = test_place(c, body, list, last, (from, to), result, locals[result].at);
        let spellings = bodies(source, c, run, result, &ty, &extra);
        // The last spelling keeps the result as a local; one before it has a `return` at the end of every path.
        let [returning, _] = spellings.as_slice() else { continue };
        let place = match sign {
            Sign::Flag => {
                let flag = !matches!(ty.as_str(), "f32" | "f64" | "float" | "double") && !locals[result].pointer;
                let constants = returning.split("return ").skip(1).all(|r| constant(r.split(';').next().unwrap_or("")));
                match tested {
                    Some(place) if flag && constants => Some(place),
                    _ => continue,
                }
            }
            Sign::Value => {
                let float = matches!(ty.as_str(), "f32" | "f64" | "float" | "double");
                let register = if float { seen_evidence.float } else { seen_evidence.integer };
                if weight == 0 || plan.moved.len() < 2 || !register || !two_kinds_of_return(returning) {
                    continue;
                }
                None
            }
        };
        let params = if params.is_empty() { "void".to_string() } else { params.join(", ") };
        let definition = format!("static inline {ty} {helper}({params}) {{\n{moved}{returning}}}\n\n");
        let mut edits = drop;
        edits.push((head, head, cs(&definition)));
        if let Some((a, b, i, value)) = folded.as_ref() {
            args[*i] = value.clone();
            let mut a = *a;
            while a > 0 && matches!(source[a - 1], ' ' | '\t') {
                a -= 1;
            }
            edits.push((a, *b + (source.get(*b) == Some(&'\n')) as usize, vec![]));
        }
        let call = format!("{helper}({})", args.join(", "));
        match place {
            Some(place) => {
                edits.push((from, skip(c, to, end), vec![]));
                edits.push((place, place + result.chars().count(), cs(&call)));
            }
            None => edits.push((from, to, cs(&format!("{result} = {call};")))),
        }
        let child = edit(source, &edits);
        if child != source {
            taken.insert(plan.result.clone());
            out.push(child);
        }
    }
    out
}

/// `variants(source, name, asm)`: the runs the target shows were inlined bodies (see the module's head).
pub fn variants(source: &[char], name: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let seen = evidence(&st(asm));
    let mut out = vec![];
    if seen.flags > 0 {
        let flags = sites(source, name, Sign::Flag, &seen, FLAGS.min(seen.flags));
        // Every flag run at once: an inlined predicate is rarely alone.
        if flags.len() > 1 {
            let mut all = flags[0].clone();
            for _ in 1..flags.len() {
                match sites(&all, name, Sign::Flag, &seen, 1).pop() {
                    Some(next) => all = next,
                    None => break,
                }
            }
            out.push(all);
        }
        out.extend(flags);
    }
    if seen.float || seen.integer {
        out.extend(sites(source, name, Sign::Value, &seen, VALUES));
    }
    let mut kept = BTreeSet::new();
    out.into_iter().filter(|t| kept.insert(t.clone())).map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "outline_inline_region.variants" => Some(list(&variants(&text(a[0]), &text(a[1]), &text(a[2])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLAG: &str = "void f(Obj *o) {\n    Box r;\n    s32 found;\n    s32 i;\n\n    make(&r, o);\n    found = 0;\n    for (i = 0; i < gCount; i++) {\n        if (gList[i].x > r.x0) {\n            found = 1;\n            break;\n        }\n    }\n    if (found) {\n        flush();\n    }\n}\n";

    fn kids(src: &str) -> Vec<String> {
        kids_of(src, FLAG_ASM)
    }

    fn kids_of(src: &str, asm: &str) -> Vec<String> {
        variants(&cs(src), &cs("f"), &cs(asm)).into_iter().map(|(_, t)| st(&t)).collect()
    }

    /// Invented listings: a flag cleared just before the test that both paths reach, and a float call's result that
    /// shares its register with a value loaded on a path jumping past the call.
    const FLAG_ASM: &str = "/* 0 80000000 00000000 */  beqz $a0, .L80000010\n/* 4 80000004 00000000 */  nop\n/* 8 80000008 00000000 */  j .L80000014\n/* C 8000000C 00000000 */  addiu $v0, $zero, 0x1\n/* 10 80000010 00000000 */  addu $v0, $zero, $zero\n/* 14 80000014 00000000 */  bnez $v0, .L80000020\n";
    const VALUE_ASM: &str = "/* 0 80000000 00000000 */  ldc1 $fv1, 0x0($at)\n/* 4 80000004 00000000 */  j func_80000018\n/* 8 80000008 00000000 */  nop\n/* C 8000000C 00000000 */  jal g\n/* 10 80000010 00000000 */  nop\n/* 14 80000014 00000000 */  mov.d $fv1, $fv0\n/* 18 80000018 00000000 */  add.d $fv1, $fv1, $ft0\n";

    #[test]
    fn target_signs() {
        assert_eq!(evidence(FLAG_ASM), Evidence { flags: 1, ..Evidence::default() });
        assert_eq!(evidence(VALUE_ASM), Evidence { float: true, ..Evidence::default() });
        // A flag cleared before the branches is not set where the paths meet; a lone call's result is no join.
        assert_eq!(evidence(&FLAG_ASM.replace("addu $v0, $zero, $zero", "nop")), Evidence::default());
        assert_eq!(evidence(&VALUE_ASM.replace("j func_80000018", "j func_80000040")), Evidence::default());
        assert_eq!(evidence(""), Evidence::default());
    }

    #[test]
    fn search_loop_becomes_predicate() {
        let k = kids(FLAG);
        assert_eq!(k.len(), 1, "{k:?}");
        assert!(k[0].starts_with("static inline s32 f_region1(Box *r_p) {\n    s32 i;\n"), "{}", k[0]);
        assert!(k[0].contains("> r_p->x0") && k[0].contains("return 1;") && k[0].contains("\n    return 0;\n}"), "{}", k[0]);
        assert!(k[0].contains("if (f_region1(&r)) {") && !k[0].contains("found = 0;") && k[0].matches("s32 i;").count() == 1, "{}", k[0]);
        // Without the sign in the target nothing is offered, and a value join is no sign for a flag.
        assert!(kids_of(FLAG, "").is_empty() && kids_of(FLAG, VALUE_ASM).is_empty());
        // A result that is read again is no flag of one test.
        assert!(kids(&FLAG.replace("flush();", "flush(found);")).is_empty());
    }

    #[test]
    fn every_flag_at_once() {
        let two = FLAG.replace("        flush();\n    }\n", "        flush();\n    }\n    big = 0;\n    if (r.x0 > 3) {\n        big = 1;\n    }\n    if (big) {\n        flush();\n    }\n").replace("    s32 i;\n", "    s32 i;\n    s32 big;\n");
        let asm = format!("{FLAG_ASM}{}", FLAG_ASM.replace("800000", "800001"));
        let k = kids_of(&two, &asm);
        assert_eq!(k.len(), 3, "{k:?}");
        assert!(k[0].contains("f_region1(") && k[0].contains("if (f_region2(") && !k[0].contains("big = 0;\n    if (r.x0"), "{}", k[0]);
    }

    #[test]
    fn run_that_cannot_leave() {
        // The index is read after the run: it can't move, and a written scalar can't be passed.
        assert!(kids(&FLAG.replace("flush();", "flush(i);")).is_empty());
        // A return inside the run.
        assert!(kids(&FLAG.replace("found = 1;\n            break;", "return;")).is_empty());
        // The result's address is taken.
        assert!(kids(&FLAG.replace("flush();", "take(&found);")).is_empty());
        // A function pointer local is not read, so nothing is offered.
        assert!(kids(&FLAG.replace("    s32 i;\n", "    s32 i;\n    void (*done)(void);\n")).is_empty());
    }

    #[test]
    fn two_returns_of_a_value() {
        let src = "f64 f(f64 x) {\n    f64 result;\n    f64 y;\n    f64 a;\n    f64 b;\n\n    y = x * 2.0;\n    if (y > 1.0) {\n        result = 1.0;\n    } else {\n        a = y * y;\n        b = a + y;\n        result = g(a / b);\n    }\n    result = result + result;\n    return result;\n}\n";
        let k = kids_of(src, VALUE_ASM);
        assert!(k.len() == 1 && k[0].contains("static inline f64 f_region1(f64 y) {\n    f64 a;\n    f64 b;\n    if") && k[0].contains("return 1.0;") && k[0].contains("return g(a / b);") && k[0].contains("result = f_region1(x * 2.0);"), "{k:?}");
        assert!(kids_of(src, "").is_empty() && kids_of(src, FLAG_ASM).is_empty());
        // Neither path calls: no join of a call's result.
        assert!(kids_of(&src.replace("g(a / b)", "a / b"), VALUE_ASM).is_empty());
        // `y` is read after the run, so it is passed and keeps its assignment.
        let read = kids_of(&src.replace("result + result;", "result + y;"), VALUE_ASM);
        assert!(read.len() == 1 && read[0].contains("y = x * 2.0;") && read[0].contains("result = f_region1(y);"), "{read:?}");
    }
}
