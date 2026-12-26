//! Rust-only repair: m2c's gotos-only draft written with loops, `if`/`else` arms, `break`, `continue` and `||`.
//!
//! m2c gives up on structure for the whole function when one join of its flow graph has two ways into a cycle (`Flowgraph is
//! not reducible, falling back to gotos-only mode.`), and writes flat blocks:
//!
//! ```text
//!     i = 0;                                      i = 0;
//!     goto test;                                  while (s[i] != 0 || (wide && s[i + 1] != 0)) {
//! second:                                             if (s[i] == 32) {
//!     if (s[i + 1] == 0) { goto done; }                   x += 4;
//! body:                                               } else {
//!     if (s[i] != 32) { goto other; }                     draw(s[i]);
//!     x += 4;                                         }
//!     goto next;                          ->          i += step;
//! other:                                          }
//!     draw(s[i]);
//! next:
//!     i += step;
//! test:
//!     if (s[i] != 0) { goto body; }
//!     if (wide != 0) { goto second; }
//! done:
//! ```
//!
//! Only the one join is at fault: a `goto` or a retry label in the source, or a loop's test that GCC copied into the block
//! that enters it (`v = i < 7;` twice). Such a copy is taken back first, which alone makes many of these flows reducible.
//! The blocks are a flow graph here: natural loops are found by dominance and closed innermost first, each region is
//! reduced (sequence, `if`, `if`/`else`, tests that share a target joined with `&&`/`||`), and an edge that fits nowhere
//! stays a `goto` to its block's own label. The arm m2c wrote first stays first, as GCC lays code out in source order. A
//! last block all paths of a loop meet in is also offered as a `for` header's step, which `continue` then reaches.
//!
//! Nothing is computed differently: every statement stays as it is, each block written once but for bare returns. No rule can
//! say it: the shape is the whole function's flow graph. The other goto modules read one loop or one arm of a
//! structured draft.
use std::collections::{BTreeMap, BTreeSet};

use super::goto_structure_repairs::{indent_of, Arena};
use super::integer_repair_support::{address_taken, view};
use super::pattern_repairs::{close, re, Edit};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "gotos_only_draft_structured",
    families: &["gotos_only_draft_structured", "goto_draft_restructured"],
    needs: &["source", "name"],
    order: 60,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

const FAMILY: &str = "gotos_only_draft_structured";
const MIXED: &str = "goto_draft_restructured";
const BLOCKS: usize = 400;

fn st(t: &[char]) -> String {
    t.iter().collect()
}

#[derive(Clone, Debug, PartialEq)]
enum S {
    Line(String),
    Label(String),
    Goto(String),
    Break,
    Continue,
    If(String, Vec<S>, Vec<S>),
    While(String, Vec<S>),
    Do(Vec<S>, String),
    For(String, String, Vec<S>),
}

#[derive(Clone, Debug, PartialEq)]
enum Term {
    Jump(usize),
    If(String, usize, usize),
    /// Its code has already left.
    Stop,
}

#[derive(Clone, Debug)]
struct Block {
    code: Vec<S>,
    term: Term,
    /// Where m2c wrote it.
    order: usize,
    name: String,
    /// Its own label is written before it: something jumps here.
    labelled: bool,
    /// The blocks its code jumps to by `goto`: they count for what is reached and what a loop holds, not for merging.
    jumps: BTreeSet<usize>,
}

impl Block {
    fn next(&self) -> Vec<usize> {
        match &self.term {
            Term::Jump(a) => vec![*a],
            Term::If(_, a, b) => vec![*a, *b],
            Term::Stop => vec![],
        }
    }

    fn aim(&mut self, from: usize, to: usize) {
        match &mut self.term {
            Term::Jump(a) if *a == from => *a = to,
            Term::If(_, a, b) => {
                if *a == from {
                    *a = to;
                }
                if *b == from {
                    *b = to;
                }
            }
            _ => {}
        }
    }
}

fn level(t: &str, ops: &[&str]) -> bool {
    let (mut depth, c) = (0, t.as_bytes());
    for i in 0..c.len() {
        match c[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            _ if depth == 0 && t.is_char_boundary(i) && ops.iter().any(|o| t[i..].starts_with(o)) => return true,
            _ => {}
        }
    }
    false
}

/// An assignment or a comma of its own, which binds looser than any test.
fn loose(t: &str) -> bool {
    let c = t.as_bytes();
    let mut depth = 0;
    (0..c.len()).any(|i| {
        match c[i] {
            b'(' | b'[' => depth += 1,
            b')' | b']' => depth -= 1,
            b',' => return depth == 0,
            b'=' => return depth == 0 && c.get(i + 1) != Some(&b'=') && !(i > 0 && matches!(c[i - 1], b'=' | b'!' | b'<' | b'>') && !(i > 1 && matches!(c[i - 1], b'<' | b'>') && c[i - 2] == c[i - 1])),
            _ => {}
        }
        false
    })
}

/// The test the other way round. Orders keep their `!`: a float's may both be false.
fn opposite(t: &str) -> String {
    let t = t.trim();
    if loose(t) {
        return format!("!({t})");
    }
    if !level(t, &["&&", "||", "?"]) {
        for (a, b) in [("!=", "=="), ("==", "!=")] {
            if level(t, &[a]) && t.matches(a).count() == 1 {
                return t.replacen(a, b, 1);
            }
        }
        if let Some(u) = t.strip_prefix("!(").and_then(|u| u.strip_suffix(')')) {
            if !level(&format!("({u}"), &[")"]) && balanced(u) {
                return u.to_string();
            }
        }
        if let Some(u) = t.strip_prefix('!').filter(|u| re(r"[\w.\->\[\]]+\Z").match_at(&cs(u), 0).is_some()) {
            return u.to_string();
        }
        if re(r"[\w.\->\[\]]+\Z").match_at(&cs(t), 0).is_some() {
            return format!("!{t}");
        }
    }
    // `!(!a || b)` as `a && !b`
    if !level(t, &["?"]) && level(t, &["||"]) != level(t, &["&&"]) {
        let (op, other) = if level(t, &["||"]) { ("||", "&&") } else { ("&&", "||") };
        let mut parts = vec![String::new()];
        for piece in t.split(op) {
            let last = parts.last_mut().unwrap();
            if last.is_empty() {
                last.push_str(piece);
            } else if balanced(last) {
                parts.push(piece.to_string());
            } else {
                last.push_str(op);
                last.push_str(piece);
            }
        }
        if parts.len() > 1 && parts.iter().all(|p| balanced(p)) {
            let flipped: Vec<String> = parts.iter().map(|p| {
                let p = p.trim();
                let o = opposite(p.strip_prefix('(').and_then(|u| u.strip_suffix(')')).filter(|u| balanced(u)).unwrap_or(p));
                if loose(&o) || level(&o, &[op, other]) { format!("({o})") } else { o }
            }).collect();
            return flipped.join(&format!(" {other} "));
        }
    }
    format!("!({t})")
}

fn balanced(t: &str) -> bool {
    let mut depth = 0i32;
    for c in t.chars() {
        depth += match c {
            '(' => 1,
            ')' => -1,
            _ => 0,
        };
        if depth < 0 {
            return false;
        }
    }
    depth == 0
}

fn both(a: &str, op: &str, b: &str) -> String {
    let other: &[&str] = if op == "&&" { &["||", "?"] } else { &["&&", "?"] };
    let w = |t: &str| if loose(t) || level(t, other) { format!("({t})") } else { t.to_string() };
    format!("{} {op} {}", w(a), w(b))
}

/// A test nothing depends on still makes its calls and reads.
fn asked(c: &str) -> Option<S> {
    re(r"\w\s*\(|(?<![=!<>])=(?!=)|\+\+|--|->|\*|\[").search(&cs(c), 0).is_some().then(|| S::Line(format!("{c};")))
}

struct Graph {
    b: Vec<Block>,
    live: BTreeSet<usize>,
    /// The block a merged one's code went to.
    home: BTreeMap<usize, usize>,
    /// An edge back that no loop took is a `goto` under its test, not after the arm beside it.
    early: bool,
}

impl Graph {
    /// Where it goes on to or jumps to.
    fn all(&self, n: usize) -> Vec<usize> {
        let mut out = self.b[n].next();
        for &t in &self.b[n].jumps {
            let mut t = t;
            while let Some(&u) = self.home.get(&t) {
                t = u;
            }
            if t != n {
                out.push(t);
            }
        }
        out
    }

    fn preds(&self, within: &BTreeSet<usize>, jumps: bool) -> BTreeMap<usize, Vec<usize>> {
        let mut out: BTreeMap<usize, Vec<usize>> = within.iter().map(|n| (*n, vec![])).collect();
        for &n in within {
            for t in if jumps { self.all(n) } else { self.b[n].next() } {
                if let Some(v) = out.get_mut(&t) {
                    v.push(n);
                }
            }
        }
        out
    }

    fn reached(&self, entry: usize, within: &BTreeSet<usize>) -> BTreeSet<usize> {
        let (mut seen, mut todo) = (BTreeSet::from([entry]), vec![entry]);
        while let Some(n) = todo.pop() {
            for t in self.all(n) {
                if within.contains(&t) && seen.insert(t) {
                    todo.push(t);
                }
            }
        }
        seen
    }

    fn dominators(&self, entry: usize) -> BTreeMap<usize, BTreeSet<usize>> {
        let preds = self.preds(&self.live, true);
        let mut dom: BTreeMap<usize, BTreeSet<usize>> = self.live.iter().map(|n| (*n, self.live.clone())).collect();
        dom.insert(entry, BTreeSet::from([entry]));
        loop {
            let mut changed = false;
            for &n in &self.live {
                if n == entry {
                    continue;
                }
                let mut new: Option<BTreeSet<usize>> = None;
                for p in &preds[&n] {
                    new = Some(match new {
                        None => dom[p].clone(),
                        Some(s) => s.intersection(&dom[p]).copied().collect(),
                    });
                }
                let mut new = new.unwrap_or_default();
                new.insert(n);
                if new != dom[&n] {
                    dom.insert(n, new);
                    changed = true;
                }
            }
            if !changed {
                return dom;
            }
        }
    }

    /// The code of `n`, for `to`.
    fn take(&mut self, n: usize, to: usize) -> Vec<S> {
        let jumps = std::mem::take(&mut self.b[n].jumps);
        self.b[to].jumps.extend(jumps);
        self.home.insert(n, to);
        std::mem::take(&mut self.b[n].code)
    }

    /// A block of its own that only leaves.
    fn leaf(&mut self, s: S, order: usize) -> usize {
        self.b.push(Block { code: vec![s], term: Term::Stop, order, name: String::new(), labelled: false, jumps: BTreeSet::new() });
        self.b.len() - 1
    }

    fn label(&mut self, n: usize) -> String {
        let name = self.b[n].name.clone();
        if !self.b[n].labelled {
            self.b[n].labelled = true;
            self.b[n].code.insert(0, S::Label(name.clone()));
        }
        name
    }

    /// Blocks after everything they lead to.
    fn inner_first(&self, entry: usize, within: &BTreeSet<usize>) -> Vec<usize> {
        let (mut seen, mut out) = (BTreeSet::new(), vec![]);
        seen.insert(entry);
        let mut todo = vec![(entry, 0)];
        while let Some((n, k)) = todo.pop() {
            match self.all(n).get(k) {
                Some(&t) => {
                    todo.push((n, k + 1));
                    if within.contains(&t) && seen.insert(t) {
                        todo.push((t, 0));
                    }
                }
                None => out.push(n),
            }
        }
        out
    }

    /// Only a return of a value at hand.
    fn bare(&self, n: usize) -> Option<String> {
        match &self.b[n].code[..] {
            [S::Line(r)] if self.b[n].term == Term::Stop && r.starts_with("return") && !r.contains('(') => Some(r.clone()),
            _ => None,
        }
    }

    /// GCC copies the first instructions of a loop's test into the block that enters it, so the loop has two ways in: a
    /// block whose end repeats another's whole code, both going on to the same place, goes through that one.
    fn one_copy(&mut self) {
        let mut merged = false;
        loop {
            let found = self.live.iter().find_map(|&q| {
                let (Term::Jump(z), code) = (&self.b[q].term, &self.b[q].code) else { return None };
                let p = self.live.iter().copied().find(|&p| p != q && self.b[p].term == Term::Jump(*z) && *z != q && !code.is_empty() && self.b[p].code.ends_with(code))?;
                Some((p, q))
            });
            let Some((p, q)) = found else { break };
            let keep = self.b[p].code.len() - self.b[q].code.len();
            self.b[p].code.truncate(keep);
            self.b[p].term = Term::Jump(q);
            merged = true;
        }
        self.skip_empty();
        if !merged {
            return;
        }
        // the value the copies were joined on is only tested now
        let mut words: BTreeMap<String, usize> = BTreeMap::new();
        for &n in &self.live {
            let cond = if let Term::If(c, ..) = &self.b[n].term { Some(c) } else { None };
            for t in self.b[n].code.iter().filter_map(|s| if let S::Line(t) = s { Some(t) } else { None }).chain(cond) {
                let t = cs(t);
                for m in re(r"[A-Za-z_]\w*").find_all(&t) {
                    *words.entry(st(&t[m[0].unwrap()..m[1].unwrap()])).or_default() += 1;
                }
            }
        }
        for n in self.live.clone() {
            // the test stands in a block of its own behind the copy
            let (at, c) = match &self.b[n].term {
                Term::If(c, ..) => (n, c.clone()),
                Term::Jump(z) if self.preds(&self.live, false)[z].len() == 1 && self.b[*z].code.is_empty() => match &self.b[*z].term {
                    Term::If(c, ..) => (*z, c.clone()),
                    _ => continue,
                },
                _ => continue,
            };
            let Some(S::Line(t)) = self.b[n].code.last() else { continue };
            let t = cs(t);
            let Some(m) = re(r"([A-Za-z_]\w*)\s*=(?!=)\s*([^;=]*(?:[=!<>]=[^;=]*)*);\Z").match_at(&t, 0) else { continue };
            let (v, e) = (st(&t[m[2].unwrap()..m[3].unwrap()]), st(&t[m[4].unwrap()..m[5].unwrap()]));
            let new = match c.strip_prefix(&v).map(str::trim) {
                Some("" | "!= 0") => e.trim().to_string(),
                Some("== 0") => opposite(&e),
                _ => continue,
            };
            if words.get(&v) != Some(&2) {
                continue;
            }
            self.b[n].code.pop();
            if let Term::If(c, ..) = &mut self.b[at].term {
                *c = new;
            }
        }
        self.skip_empty();
    }

    /// The blocks from whose top `v` is read before it is set.
    fn wanted(&self, v: &str) -> BTreeSet<usize> {
        let named = re(&format!(r"\b{v}\b"));
        let reads = |t: &str| {
            let own = set(&S::Line(t.to_string())).is_some_and(|s| s.0 == *v);
            named.find_all(&cs(t)).len() > usize::from(own)
        };
        let mut wanted: BTreeSet<usize> = BTreeSet::new();
        loop {
            let before = wanted.len();
            for &n in &self.live {
                let first = self.b[n].code.iter().find_map(|s| match s {
                    S::Line(t) if reads(t) => Some(true),
                    s if set(s).is_some_and(|s| s.0 == *v) => Some(false),
                    _ => None,
                });
                let test = matches!(&self.b[n].term, Term::If(c, ..) if reads(c));
                if first.unwrap_or_else(|| test || self.b[n].next().iter().any(|t| wanted.contains(t))) {
                    wanted.insert(n);
                }
            }
            if wanted.len() == before {
                return wanted;
            }
        }
    }

    /// A constant set before a test (it stood in the branch's delay slot) that only one way on reads, set on that way.
    fn sunk(&mut self, locals: &BTreeSet<String>) {
        for n in self.live.clone() {
            let Term::If(c, t, f) = self.b[n].term.clone() else { continue };
            let Some((v, e)) = self.b[n].code.last().and_then(set) else { continue };
            if t == f || !locals.contains(&v) || re(r"-?\s*(?:0x[0-9A-Fa-f]+|\d+)\Z").match_at(&cs(&e), 0).is_none() || re(&format!(r"\b{v}\b")).search(&cs(&c), 0).is_some() {
                continue;
            }
            let wanted = self.wanted(&v);
            let to = match (wanted.contains(&t), wanted.contains(&f)) {
                (true, false) => t,
                (false, true) => f,
                _ => continue,
            };
            let line = self.b[n].code.pop().unwrap();
            let order = self.b[to].order;
            let new = self.leaf(line, order);
            self.b[new].name = format!("set_{new}");
            self.b[new].term = Term::Jump(to);
            self.live.insert(new);
            self.b[n].aim(to, new);
        }
    }

    /// A constant or a plain name set to a local that is set again, or never read, on every way on.
    fn unread(&mut self, locals: &BTreeSet<String>) {
        for v in locals {
            let named = re(&format!(r"\b{v}\b"));
            let reads = |t: &str| {
                let own = set(&S::Line(t.to_string())).is_some_and(|s| s.0 == *v);
                named.find_all(&cs(t)).len() > usize::from(own)
            };
            let wanted = self.wanted(v);
            for n in self.live.clone() {
                let mut need = matches!(&self.b[n].term, Term::If(c, ..) if reads(c)) || self.b[n].next().iter().any(|t| wanted.contains(t));
                for k in (0..self.b[n].code.len()).rev() {
                    let S::Line(t) = self.b[n].code[k].clone() else { continue };
                    if let Some((_, e)) = set(&S::Line(t.clone())).filter(|s| s.0 == *v) {
                        if !need && re(r"(?:-?\s*(?:0x[0-9A-Fa-f]+|\d+)|[A-Za-z_]\w*)\Z").match_at(&cs(&e), 0).is_some() {
                            self.b[n].code.remove(k);
                            continue;
                        }
                        need = false;
                    }
                    need |= reads(&t);
                }
            }
        }
    }

    /// `v = E; if (v == 0)` with no other use of `v`, as the test of `E`.
    fn tested(&mut self, locals: &BTreeSet<String>) {
        for n in self.live.clone() {
            let Term::If(c, ..) = self.b[n].term.clone() else { continue };
            let Some((v, e)) = self.b[n].code.last().and_then(set) else { continue };
            let new = match c.strip_prefix(v.as_str()).map(str::trim) {
                Some("" | "!= 0") => e,
                Some("== 0") => opposite(&e),
                _ => continue,
            };
            let named = re(&format!(r"\b{v}\b"));
            let uses: usize = self.live.iter().map(|&n| {
                let cond = if let Term::If(c, ..) = &self.b[n].term { named.find_all(&cs(c)).len() } else { 0 };
                cond + mentions(&self.b[n].code, &v)
            }).sum();
            if uses != 2 || !locals.contains(&v) {
                continue;
            }
            self.b[n].code.pop();
            if let Term::If(c, ..) = &mut self.b[n].term {
                *c = new;
            }
        }
    }

    /// A block only one other goes on to, as part of that one.
    fn chained(&mut self) {
        loop {
            let preds = self.preds(&self.live, false);
            let found = self.live.iter().find_map(|&n| match self.b[n].term {
                Term::Jump(z) if z != n && z != 0 && preds.get(&z).is_some_and(|p| p.len() == 1) => Some((n, z)),
                _ => None,
            });
            let Some((n, z)) = found else { break };
            let more = std::mem::take(&mut self.b[z].code);
            self.b[n].code.extend(more);
            self.b[n].term = self.b[z].term.clone();
            self.live.remove(&z);
        }
    }

    /// `r = 1;` before a shared `return r;` returns by itself, so a loop can leave through it.
    fn settled(&mut self) {
        for n in self.live.clone() {
            let Term::Jump(z) = self.b[n].term else { continue };
            let (Some(back), Some((v, _))) = (self.bare(z), self.b[n].code.last().and_then(set)) else { continue };
            if back.trim() != format!("return {v};") {
                continue;
            }
            let mut code = self.b[n].code.clone();
            code.push(S::Line(back));
            let before = code.len();
            returned(&mut code);
            if code.len() < before {
                self.b[n].code = code;
                self.b[n].term = Term::Stop;
            }
        }
    }

    /// What leads to a block that only goes on leads to where it goes.
    fn skip_empty(&mut self) {
        for e in self.live.clone() {
            let Term::Jump(z) = self.b[e].term else { continue };
            if e == 0 || z == e || !self.b[e].code.is_empty() {
                continue;
            }
            for n in self.live.clone() {
                self.b[n].aim(e, z);
            }
            self.live.remove(&e);
        }
    }

    /// Tests that share a target joined everywhere, before a loop's edges become `break` and `continue`.
    fn join(&mut self, entry: usize) {
        loop {
            self.live = self.reached(entry, &self.live.clone());
            let preds = self.preds(&self.live, false);
            let single = |n: usize| n != entry && preds.get(&n).is_some_and(|p| p.len() == 1);
            if !self.live.clone().iter().rev().any(|&n| self.shorten(n, &single)) {
                return;
            }
        }
    }

    /// A bare return written wherever it is reached.
    fn spread(&mut self) {
        for n in self.live.clone() {
            for t in self.b[n].next() {
                if self.bare(t).is_some() && self.preds(&self.live, false)[&t].len() > 1 {
                    let mut copy = self.b[t].clone();
                    copy.name = format!("{}_{n}", copy.name);
                    self.b.push(copy);
                    let new = self.b.len() - 1;
                    self.live.insert(new);
                    self.b[n].aim(t, new);
                }
            }
        }
    }

    /// `within`, entered at `entry`, as one block that has left.
    fn reduce(&mut self, entry: usize, mut within: BTreeSet<usize>) -> Option<()> {
        let mut rounds = 0;
        loop {
            rounds += 1;
            if rounds > 4000 {
                return None;
            }
            within = self.reached(entry, &within);
            if within.iter().all(|n| self.b[*n].term == Term::Stop) {
                // blocks only a goto reaches follow, in m2c's order
                let mut rest: Vec<usize> = within.iter().copied().filter(|n| *n != entry).collect();
                rest.sort_by_key(|n| self.b[*n].order);
                for n in rest {
                    let more = self.take(n, entry);
                    self.b[entry].code.extend(more);
                }
                return Some(());
            }
            let preds = self.preds(&within, false);
            let single = |n: usize| n != entry && preds.get(&n).is_some_and(|p| p.len() == 1);
            let order = self.inner_first(entry, &within);
            if order.iter().any(|&n| self.shorten(n, &single)) || order.iter().any(|&n| self.fold(n, entry, &single)) {
                continue;
            }
            // an edge that fits nowhere: one that goes back, else one that skips furthest
            let mut worst: Option<((bool, usize), usize, usize)> = None;
            for (&to, from) in &preds {
                if to != entry && from.len() < 2 {
                    continue;
                }
                for &p in from {
                    // the entry comes first, wherever GCC laid it
                    let place = |n: usize| if n == entry { 0 } else { self.b[n].order + 1 };
                    let (a, b) = (place(p), place(to));
                    let key = (a >= b, a.abs_diff(b));
                    if worst.is_none_or(|w| key > w.0) {
                        worst = Some((key, p, to));
                    }
                }
            }
            let (_, p, to) = worst?;
            let name = self.label(to);
            let order = self.b[p].order;
            let l = self.leaf(S::Goto(name), order);
            self.b[l].jumps.insert(to);
            within.insert(l);
            self.b[p].aim(to, l);
        }
    }

    /// Two tests that share a target as one.
    fn shorten(&mut self, n: usize, single: &dyn Fn(usize) -> bool) -> bool {
        let Term::If(c, t, f) = self.b[n].term.clone() else { return false };
        for (next, other, on) in [(f, t, false), (t, f, true)] {
            if next == n || next == other || !single(next) || !self.b[next].code.is_empty() {
                continue;
            }
            let Term::If(d, x, y) = self.b[next].term.clone() else { continue };
            if x == next || y == next {
                continue;
            }
            // `on`: the second test is asked when the first holds
            let new = match (on, x == other, y == other) {
                (false, true, false) => Term::If(both(&c, "||", &d), other, y),
                (false, false, true) => Term::If(both(&opposite(&c), "&&", &d), x, other),
                (true, true, false) => Term::If(both(&c, "&&", &opposite(&d)), y, other),
                (true, false, true) => Term::If(both(&c, "&&", &d), x, other),
                _ => continue,
            };
            self.b[n].term = new;
            return true;
        }
        false
    }

    fn fold(&mut self, n: usize, entry: usize, single: &dyn Fn(usize) -> bool) -> bool {
        match self.b[n].term.clone() {
            Term::Jump(t) if t != n && single(t) => {
                let more = self.take(t, n);
                self.b[n].code.extend(more);
                self.b[n].term = self.b[t].term.clone();
                true
            }
            Term::If(c, t, f) if t == f => {
                self.b[n].code.extend(asked(&c));
                self.b[n].term = Term::Jump(t);
                true
            }
            Term::If(c, t, f) => {
                let ends = |g: &Graph, a: usize| single(a) && a != n && g.b[a].term == Term::Stop;
                let to = |g: &Graph, a: usize| match g.b[a].term {
                    Term::Jump(z) if single(a) && a != n => Some(z),
                    _ => None,
                };
                let back = |g: &Graph, a: usize| g.early && n != entry && g.b[a].order <= g.b[n].order;
                // a lone jump goes under the test, else the arm m2c wrote first
                let jump = |g: &Graph, a: usize| matches!(g.b[a].code[..], [S::Goto(_) | S::Break | S::Continue]);
                let first = match (self.early && jump(self, t), self.early && jump(self, f)) {
                    (true, false) => false,
                    (false, true) => true,
                    _ => self.b[f].order < self.b[t].order,
                };
                let (yes, no, rest) = if ends(self, t) && ends(self, f) {
                    if first { (None, Some(f), Term::Jump(t)) } else { (Some(t), None, Term::Jump(f)) }
                } else if to(self, t) == Some(f) {
                    (Some(t), None, Term::Jump(f))
                } else if to(self, f) == Some(t) {
                    (None, Some(f), Term::Jump(t))
                } else if let (Some(a), Some(b)) = (to(self, t), to(self, f)) {
                    if a != b {
                        return false;
                    }
                    (Some(t), Some(f), Term::Jump(a))
                } else if ends(self, t) && !back(self, f) {
                    (Some(t), None, Term::Jump(f))
                } else if ends(self, f) && !back(self, t) {
                    (None, Some(f), Term::Jump(t))
                } else {
                    return false;
                };
                let a = yes.map(|y| self.take(y, n)).unwrap_or_default();
                let b = no.map(|y| self.take(y, n)).unwrap_or_default();
                let s = match (a.is_empty(), b.is_empty()) {
                    (true, true) => asked(&c),
                    (true, false) => Some(S::If(opposite(&c), b, vec![])),
                    (false, true) => Some(S::If(c, a, vec![])),
                    _ if first => Some(S::If(opposite(&c), b, a)),
                    _ => Some(S::If(c, a, b)),
                };
                self.b[n].code.extend(s);
                self.b[n].term = rest;
                true
            }
            _ => false,
        }
    }

    /// The innermost natural loop closed to one block. `None`: none left; `Some(false)`: gave up.
    fn close_loop(&mut self, entry: usize, step: bool) -> Option<bool> {
        self.live = self.reached(entry, &self.live.clone());
        let dom = self.dominators(entry);
        let preds = self.preds(&self.live, true);
        let mut best: Option<(usize, BTreeSet<usize>)> = None;
        let heads: BTreeSet<usize> = self.live.iter().flat_map(|&n| self.b[n].next().into_iter().filter(|t| dom[&n].contains(t)).collect::<Vec<_>>()).collect();
        for h in heads {
            let mut body = BTreeSet::from([h]);
            let mut todo: Vec<usize> = preds[&h].iter().copied().filter(|p| dom[p].contains(&h)).collect();
            while let Some(n) = todo.pop() {
                if body.insert(n) {
                    todo.extend(preds[&n].iter().copied());
                }
            }
            if best.as_ref().is_none_or(|b| body.len() < b.1.len()) {
                best = Some((h, body));
            }
        }
        let (h, body) = best?;
        let last = body.iter().map(|n| self.b[*n].order).max()?;
        let mut exits: BTreeMap<usize, usize> = BTreeMap::new();
        for &n in &body {
            for t in self.b[n].next().into_iter().filter(|t| !body.contains(t)) {
                *exits.entry(t).or_default() += 1;
            }
        }
        // where it goes on: by its head's own test, else where most leave to
        let own = match &self.b[h].term {
            Term::If(_, a, b) if self.b[h].code.is_empty() && body.contains(a) != body.contains(b) => Some(if body.contains(a) { *b } else { *a }),
            _ => None,
        };
        let follow = exits.iter().max_by_key(|(t, n)| (**n, Some(**t) == own, self.b[**t].order > last, std::cmp::Reverse(self.b[**t].order))).map(|(t, _)| *t);
        // the block every way round goes through, if it only steps
        let back: Vec<usize> = preds[&h].iter().copied().filter(|p| body.contains(p)).collect();
        let latch = match back[..] {
            [u] if step && u != h && self.b[u].term == Term::Jump(h) && preds[&u].len() > 1 => {
                let lines = &self.b[u].code;
                let simple = re(r"[^;{}?]*[^=!<>]=(?!=)[^;{}]*;\Z|\w+(?:\+\+|--);\Z");
                (!lines.is_empty() && lines.len() <= 3 && lines.iter().all(|l| matches!(l, S::Line(t) if simple.match_at(&cs(t), 0).is_some() && !t.contains('\n')))).then_some(u)
            }
            _ => None,
        };
        let mut inner = body.clone();
        if let Some(u) = latch {
            inner.remove(&u);
        }
        for n in body.iter().copied().filter(|n| Some(*n) != latch) {
            for t in self.b[n].next() {
                let order = self.b[n].order;
                let s = if t == h || Some(t) == latch {
                    S::Continue
                } else if Some(t) == follow {
                    S::Break
                } else if let (false, Some(r)) = (body.contains(&t), self.bare(t)) {
                    S::Line(r)
                } else if !body.contains(&t) {
                    let name = self.label(t);
                    S::Goto(name)
                } else {
                    continue;
                };
                let jumps = matches!(s, S::Goto(_));
                let l = self.leaf(s, order);
                if jumps {
                    self.b[l].jumps.insert(t);
                }
                inner.insert(l);
                self.b[n].aim(t, l);
            }
        }
        if self.reduce(h, inner).is_none() {
            return Some(false);
        }
        let mut code = std::mem::take(&mut self.b[h].code);
        // jumps to the loop's head come round, and enter it, at the label before it
        let label = match code.first() {
            Some(S::Label(_)) => Some(code.remove(0)),
            _ => None,
        };
        tail(&mut code);
        let done = match latch {
            Some(u) => {
                let step: Vec<String> = self.take(u, h).into_iter().map(|l| if let S::Line(t) = l { t.trim_end_matches(';').to_string() } else { String::new() }).collect();
                let cond = head_test(&mut code).unwrap_or_default();
                S::For(cond, step.join(", "), code)
            }
            None => looped(code),
        };
        self.b[h].code = label.into_iter().chain([done]).collect();
        self.b[h].term = follow.map_or(Term::Stop, Term::Jump);
        for n in body {
            if n != h {
                self.live.remove(&n);
            }
        }
        Some(true)
    }
}

/// `if (c) { break; }` at the start: the test that stays.
fn head_test(code: &mut Vec<S>) -> Option<String> {
    match code.first() {
        Some(S::If(c, a, b)) if a[..] == [S::Break] => {
            let (c, b) = (opposite(c), b.clone());
            code.splice(..1, b);
            Some(c)
        }
        Some(S::If(c, a, b)) if b[..] == [S::Break] => {
            let (c, a) = (c.clone(), a.clone());
            code.splice(..1, a);
            Some(c)
        }
        // everything under the test, and out after it
        Some(S::If(c, a, b)) if code.len() == 2 && b.is_empty() && code[1] == S::Break => {
            let (c, a) = (c.clone(), a.clone());
            let ends = matches!(a.last(), Some(S::Continue));
            if !ends {
                return None;
            }
            *code = a;
            tail(code);
            Some(c)
        }
        _ => None,
    }
}

fn looped(mut code: Vec<S>) -> S {
    if let Some(c) = head_test(&mut code) {
        return S::While(c, code);
    }
    let foot = match &code[..] {
        [.., S::If(c, a, b)] if a[..] == [S::Break] && b.is_empty() => Some((opposite(c), 1)),
        [.., S::If(c, a, b), S::Break] if a[..] == [S::Continue] && b.is_empty() => Some((c.clone(), 2)),
        _ => None,
    };
    if let Some((c, n)) = foot {
        if !goes_on(&code[..code.len() - n]) {
            code.truncate(code.len() - n);
            return S::Do(code, c);
        }
    }
    S::While("1".into(), code)
}

/// A `continue` of this loop's own.
fn goes_on(code: &[S]) -> bool {
    code.iter().any(|s| match s {
        S::Continue => true,
        S::If(_, a, b) => goes_on(a) || goes_on(b),
        _ => false,
    })
}

/// A `continue` with nothing after it says nothing.
fn tail(code: &mut Vec<S>) {
    if code.last() == Some(&S::Continue) && !matches!(code.len().checked_sub(2).map(|k| &code[k]), Some(S::Label(_))) {
        // `if (c) { continue; } break;` keeps its own
        code.pop();
    }
    if let Some(S::If(_, a, b)) = code.last_mut() {
        if a[..] != [S::Continue] {
            tail(a);
        }
        if b[..] != [S::Continue] {
            tail(b);
        }
    }
}

/// A bare `return;` where the function ends anyway.
fn unreturned(code: &mut Vec<S>) {
    if code.last() == Some(&S::Line("return;".into())) && !matches!(code.len().checked_sub(2).map(|k| &code[k]), Some(S::Label(_))) {
        code.pop();
    }
    if let Some(S::If(_, a, b)) = code.last_mut() {
        for arm in [a, b] {
            if arm.len() > 1 {
                unreturned(arm);
            }
        }
    }
}

/// No `goto` to the very next line.
fn plain(code: &mut Vec<S>) {
    let mut k = 0;
    while k < code.len() {
        if let (S::Goto(a), Some(S::Label(b))) = (&code[k], code.get(k + 1)) {
            if a == b {
                code.remove(k);
                continue;
            }
        }
        match &mut code[k] {
            S::If(_, a, b) => {
                plain(a);
                plain(b);
            }
            S::While(_, a) | S::Do(a, _) | S::For(_, _, a) => plain(a),
            _ => {}
        }
        k += 1;
    }
}

fn aimed(code: &[S], out: &mut BTreeSet<String>) {
    for s in code {
        match s {
            S::Goto(n) => {
                out.insert(n.clone());
            }
            S::If(_, a, b) => {
                aimed(a, out);
                aimed(b, out);
            }
            S::While(_, a) | S::Do(a, _) | S::For(_, _, a) => aimed(a, out),
            _ => {}
        }
    }
}

fn unlabel(code: &mut Vec<S>, used: &BTreeSet<String>) {
    code.retain(|s| !matches!(s, S::Label(n) if !used.contains(n)));
    for s in code.iter_mut() {
        match s {
            S::If(_, a, b) => {
                unlabel(a, used);
                unlabel(b, used);
            }
            S::While(_, a) | S::Do(a, _) | S::For(_, _, a) => unlabel(a, used),
            _ => {}
        }
    }
}

fn write(code: &[S], pad: &str, out: &mut String) {
    let deeper = format!("{pad}    ");
    for (k, s) in code.iter().enumerate() {
        match s {
            S::Line(t) => out.push_str(&format!("{pad}{}\n", t.replace('\n', &format!("\n{pad}")))),
            S::Label(n) => {
                out.push_str(&format!("{}{n}:{}\n", &pad[..pad.len().saturating_sub(4)], if k + 1 == code.len() { ";" } else { "" }));
            }
            S::Goto(n) => out.push_str(&format!("{pad}goto {n};\n")),
            S::Break => out.push_str(&format!("{pad}break;\n")),
            S::Continue => out.push_str(&format!("{pad}continue;\n")),
            S::If(c, a, b) => {
                out.push_str(&format!("{pad}if ({c}) {{\n"));
                write(a, &deeper, out);
                if let ([S::If(..)], false) = (&b[..], a.is_empty()) {
                    let mut rest = String::new();
                    write(b, pad, &mut rest);
                    out.push_str(&format!("{pad}}} else {}", rest.trim_start()));
                    continue;
                }
                if !b.is_empty() {
                    out.push_str(&format!("{pad}}} else {{\n"));
                    write(b, &deeper, out);
                }
                out.push_str(&format!("{pad}}}\n"));
            }
            S::While(c, a) => {
                out.push_str(&format!("{pad}while ({c}) {{\n"));
                write(a, &deeper, out);
                out.push_str(&format!("{pad}}}\n"));
            }
            S::Do(a, c) => {
                out.push_str(&format!("{pad}do {{\n"));
                write(a, &deeper, out);
                out.push_str(&format!("{pad}}} while ({c});\n"));
            }
            S::For(c, step, a) => {
                out.push_str(&format!("{pad}for (; {c}; {step}) {{\n"));
                write(a, &deeper, out);
                out.push_str(&format!("{pad}}}\n"));
            }
        }
    }
}

/// One line of the function with every arm and loop opened: what blocks are made from.
enum Flat {
    Line(String),
    Label(String),
    Goto(String),
    /// `if (c) goto L;`
    When(String, String),
}

struct Lower<'a> {
    source: &'a [char],
    clean: &'a [char],
    arena: &'a Arena,
    /// Only labels, jumps and `if (c) { goto L; }`: m2c's gotos-only mode.
    flat: bool,
    made: usize,
    out: Vec<Flat>,
}

impl Lower<'_> {
    fn text(&self, s: usize) -> String {
        let (a, b) = (self.arena.sts[s].start, self.arena.sts[s].end);
        dedented(&st(&self.source[a..b]), indent_of(self.source, a).len())
    }

    fn cond(&self, c: (usize, usize)) -> String {
        st(&self.source[c.0..c.1]).split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// A place no label of the source names.
    fn place(&mut self) -> String {
        self.made += 1;
        format!("@{}", self.made)
    }

    /// Nothing jumps out of it or into it, so it stays as it is written.
    fn whole(&self, s: usize) -> bool {
        let t = &self.clean[self.arena.sts[s].start..self.arena.sts[s].end];
        re(r"\b(?:goto|continue|break|return)\b|[;{}]\s*(?!default\b)[A-Za-z_]\w*\s*:(?!:)").search(t, 0).is_none()
    }

    /// A switch's own breaks and returns are its own.
    fn own_switch(&self, s: usize) -> bool {
        let t = &self.clean[self.arena.sts[s].start..self.arena.sts[s].end];
        re(r"\b(?:goto|continue)\b|[;{}]\s*(?!default\b)[A-Za-z_]\w*\s*:(?!:)").search(t, 0).is_none()
    }

    /// `out` and `on`: where a `break` and a `continue` go.
    fn list(&mut self, list: usize, out: Option<&str>, on: Option<&str>) -> Option<()> {
        for &s in &self.arena.lists[list] {
            let x = &self.arena.sts[s];
            if matches!(x.kind, "label" | "goto" | "simple" | "if") || !self.flat {
                self.one(s, out, on)?;
            } else {
                return None;
            }
        }
        Some(())
    }

    fn one(&mut self, s: usize, out: Option<&str>, on: Option<&str>) -> Option<()> {
        let x = &self.arena.sts[s];
        let fence = x.kind == "do" && x.cond.is_some_and(|c| self.cond(c) == "0");
        // a block that only fences its lines with `do { .. } while (0)`
        let fence = fence || matches!(x.kind, "block") && re(r"\bwhile\s*\(\s*0\s*\)").search(&self.clean[x.start..x.end], 0).is_some();
        if !self.flat && !fence && matches!(x.kind, "if" | "do" | "while" | "for" | "block") && self.whole(s) || x.kind == "switch" && self.own_switch(s) {
            let t = self.text(s);
            self.out.push(Flat::Line(t));
            return Some(());
        }
        match x.kind {
            "label" => self.out.push(Flat::Label(st(x.name.as_ref()?))),
            "goto" => self.out.push(Flat::Goto(st(x.target.as_ref()?))),
            "simple" => {
                let t = self.text(s);
                if re(r"\bgoto\b").search(&cs(&t), 0).is_some() {
                    return None;
                }
                self.out.push(Flat::Line(t));
            }
            "jump" => {
                let brk = re(r"break\b").match_at(&self.clean[x.start..x.end], 0).is_some();
                self.out.push(Flat::Goto(if brk { out } else { on }?.to_string()));
            }
            "if" => {
                let c = self.cond(x.cond?);
                let then = x.then.as_ref()?.list;
                if let ([g], None) = (&self.arena.lists[then][..], &x.other) {
                    if self.arena.sts[*g].kind == "goto" {
                        self.out.push(Flat::When(c, st(self.arena.sts[*g].target.as_ref()?)));
                        return Some(());
                    }
                }
                if self.flat {
                    return None;
                }
                let end = self.place();
                let other = if x.other.is_some() { self.place() } else { end.clone() };
                self.out.push(Flat::When(opposite(&c), other.clone()));
                self.arm(then, out, on)?;
                if let Some(o) = &x.other {
                    self.out.push(Flat::Goto(end.clone()));
                    self.out.push(Flat::Label(other));
                    self.arm(o.list, out, on)?;
                }
                self.out.push(Flat::Label(end));
            }
            "block" => self.arm(x.body.as_ref()?.list, out, on)?,
            "do" | "while" | "for" => {
                let (head, next, end) = (self.place(), self.place(), self.place());
                let body = x.body.as_ref()?.list;
                let text = self.cond(x.cond?);
                let mut step = None;
                let mut test = Some(text.clone());
                if x.kind == "for" {
                    let parts: Vec<&str> = text.split(';').map(str::trim).collect();
                    let [a, b, c] = parts[..] else { return None };
                    if !a.is_empty() {
                        self.out.push(Flat::Line(format!("{a};")));
                    }
                    test = (!b.is_empty()).then(|| b.to_string());
                    step = (!c.is_empty()).then(|| format!("{c};"));
                }
                let test = test.filter(|t| t != "1");
                self.out.push(Flat::Label(head.clone()));
                if let (Some(t), true) = (&test, x.kind != "do") {
                    self.out.push(Flat::When(opposite(t), end.clone()));
                }
                self.arm(body, Some(&end), Some(&next))?;
                self.out.push(Flat::Label(next));
                self.out.extend(step.map(Flat::Line));
                match test {
                    Some(t) if x.kind == "do" => {
                        if t != "0" {
                            self.out.push(Flat::When(t, head));
                        }
                    }
                    _ => self.out.push(Flat::Goto(head)),
                }
                self.out.push(Flat::Label(end));
            }
            _ => return None,
        }
        Some(())
    }

    /// A list of its own; one that declares its own locals is not opened.
    fn arm(&mut self, list: usize, out: Option<&str>, on: Option<&str>) -> Option<()> {
        if self.arena.lists[list].iter().any(|&s| self.arena.sts[s].kind == "simple" && declaration(&self.text(s))) {
            return None;
        }
        self.list(list, out, on)
    }
}

fn declaration(t: &str) -> bool {
    re(r"(?!return\b|goto\b)(?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*(?:\s*\*+\s*|\s+)[A-Za-z_]\w*\s*(?:\[[^;]*)?;\Z").match_at(&cs(t), 0).is_some()
        || re(r"(?:[su](?:8|16|32|64)|f32|f64|int|char|float)\b[^;(]*=").match_at(&cs(t), 0).is_some()
}

/// The lines after the first, less the first one's own indentation.
fn dedented(t: &str, by: usize) -> String {
    let mut lines = t.split('\n');
    let mut out = lines.next().unwrap_or("").to_string();
    for l in lines {
        let blank = l.len() - l.trim_start_matches(' ').len();
        out.push('\n');
        out.push_str(&l[blank.min(by)..]);
    }
    out
}

/// A new block at each label and after each jump.
fn blocks(flat: Vec<Flat>) -> Option<Vec<Block>> {
    let mut blocks: Vec<Block> = vec![];
    let mut names: BTreeMap<String, usize> = BTreeMap::new();
    let mut aims: Vec<(usize, String, Option<String>)> = vec![];
    let fresh = |blocks: &mut Vec<Block>| {
        let n = blocks.len();
        blocks.push(Block { code: vec![], term: Term::Stop, order: n, name: String::new(), labelled: false, jumps: BTreeSet::new() });
    };
    fresh(&mut blocks);
    let mut open = true;
    for x in flat {
        if let Flat::Label(n) = x {
            let now = blocks.len() - 1;
            if open && (!blocks[now].code.is_empty() || !blocks[now].name.is_empty() || now == 0) {
                fresh(&mut blocks);
                blocks[now].term = Term::Jump(now + 1);
            } else if !open {
                fresh(&mut blocks);
            }
            let now = blocks.len() - 1;
            blocks[now].name = n.clone();
            names.insert(n, now);
            open = true;
            continue;
        }
        if !open {
            fresh(&mut blocks);
            open = true;
        }
        let now = blocks.len() - 1;
        match x {
            Flat::Goto(t) => {
                aims.push((now, t, None));
                open = false;
            }
            Flat::When(c, t) => {
                aims.push((now, t, Some(c)));
                fresh(&mut blocks);
            }
            Flat::Line(t) => {
                open = re(r"return\b").match_at(&cs(&t), 0).is_none();
                blocks[now].code.push(S::Line(t));
            }
            Flat::Label(_) => {}
        }
        if blocks.len() > BLOCKS {
            return None;
        }
    }
    let last = blocks.len() - 1;
    if open {
        blocks[last].code.push(S::Line("return;".into()));
    }
    for (n, target, cond) in aims {
        let t = *names.get(&target)?;
        blocks[n].term = match cond {
            None => Term::Jump(t),
            Some(c) => Term::If(c, t, n + 1),
        };
    }
    let mut k = 0;
    for (n, b) in blocks.iter_mut().enumerate() {
        if b.name.is_empty() || b.name.starts_with('@') {
            while names.contains_key(&format!("join_{}", k + n)) {
                k += 1;
            }
            b.name = format!("join_{}", k + n);
        }
    }
    Some(blocks)
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(&'static str, Text)> {
    found(source, name).unwrap_or_default()
}

fn found(source: &[char], name: &[char]) -> Option<Vec<(&'static str, Text)>> {
    let part = view(source, name)?;
    let end = close(&part.clean, part.opening, '{', '}')?;
    let body = &part.clean[part.opening..end];
    let gotos = re(r"\bgoto\b").find_all(body).len();
    if gotos == 0 || re(r"\b(?:asm|__asm__)\b").search(body, 0).is_some() {
        return None;
    }
    let mut arena = Arena::empty();
    let top = arena.parse(&part.clean, part.opening + 1, end - 1).ok()?;
    let list = arena.lists[top].clone();
    let from = list.iter().position(|&s| arena.sts[s].kind != "simple" || !declaration(&st(&source[arena.sts[s].start..arena.sts[s].end])))?;
    let list = &list[from..];
    let mut lower = Lower { source, clean: &part.clean, arena: &arena, flat: true, made: 0, out: vec![] };
    let run = |l: &mut Lower| list.iter().try_for_each(|&s| if l.flat && !matches!(l.arena.sts[s].kind, "label" | "goto" | "simple" | "if") { None } else { l.one(s, None, None) });
    let flat = gotos >= 3 && run(&mut lower).is_some();
    if !flat {
        lower = Lower { source, clean: &part.clean, arena: &arena, flat: false, made: 0, out: vec![] };
        run(&mut lower)?;
    }
    let family = if flat { FAMILY } else { MIXED };
    // the locals nothing takes the address of
    let locals: BTreeSet<String> = arena.lists[top][..from].iter().filter_map(|&s| {
        let t = cs(&st(&source[arena.sts[s].start..arena.sts[s].end]));
        let m = re(r"[^;\[\]]*?([A-Za-z_]\w*)\s*;\Z").match_at(&t, 0)?;
        Some(st(&t[m[2]?..m[3]?]))
    }).filter(|n| !address_taken(body, &cs(n))).collect();
    let blocks = blocks(lower.out)?;
    let mut graph = Graph { live: (0..blocks.len()).collect(), b: blocks, home: BTreeMap::new(), early: true };
    graph.one_copy();
    if !flat {
        graph.skip_empty();
        graph.live = graph.reached(0, &graph.live.clone());
        graph.unread(&locals);
        graph.skip_empty();
        graph.chained();
        graph.sunk(&locals);
        graph.tested(&locals);
        graph.skip_empty();
        graph.settled();
    }
    graph.join(0);
    let (first, whole) = (arena.sts[list[0]].start, arena.sts[*list.last()?].end);
    let pad = st(&indent_of(source, first));
    let pad = if pad.trim().is_empty() && !pad.is_empty() { pad } else { "    ".into() };
    let front = source[..first].iter().rposition(|c| *c == '\n').map_or(0, |i| i + 1);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for (step, early) in [(true, true), (true, false), (false, true), (false, false)] {
        let mut g = Graph { b: graph.b.clone(), live: graph.live.clone(), home: BTreeMap::new(), early };
        let mut n = 0;
        let ok = loop {
            match g.close_loop(0, step) {
                None => break true,
                Some(false) => break false,
                Some(true) => n += 1,
            }
            if n > BLOCKS {
                break false;
            }
        };
        g.spread();
        if !ok || g.reduce(0, g.live.clone()).is_none() {
            continue;
        }
        let mut code = std::mem::take(&mut g.b[0].code);
        plain(&mut code);
        let mut used = BTreeSet::new();
        aimed(&code, &mut used);
        unlabel(&mut code, &used);
        unreturned(&mut code);
        let mut forms = vec![];
        if !flat {
            returned(&mut code);
            let mut walk = code.clone();
            if step && walked(&mut walk, &locals) {
                forms.push(walk);
            }
        }
        forms.push(code);
        for code in forms {
            let mut text = String::new();
            write(&code, &pad, &mut text);
            let mut to = whole;
            if source.get(to) == Some(&'\n') {
                to += 1;
            } else {
                text.pop();
            }
            let edits: [Edit; 1] = [(front, to, cs(&text))];
            let t = super::integer_repair_support::edit(source, &edits);
            if t != source && !out.iter().any(|o| o.1 == t) {
                out.push((family, t));
            }
        }
    }
    Some(out)
}

/// `v = 1; return v;` as `return 1;`
fn returned(code: &mut Vec<S>) {
    for k in (1..code.len()).rev() {
        if let (S::Line(a), S::Line(b)) = (&code[k - 1], &code[k]) {
            let literal = |e: &str| re(r"-?\s*(?:0x[0-9A-Fa-f]+|\d+)\Z").match_at(&cs(e), 0).is_some();
            let new = set(&S::Line(a.clone())).filter(|(v, e)| literal(e) && b.trim() == format!("return {v};")).map(|(_, e)| format!("return {e};"));
            if let Some(new) = new {
                code[k] = S::Line(new);
                code.remove(k - 1);
            }
        }
    }
    for s in code.iter_mut() {
        match s {
            S::If(_, a, b) => {
                returned(a);
                returned(b);
            }
            S::While(_, a) | S::Do(a, _) | S::For(_, _, a) => returned(a),
            _ => {}
        }
    }
}

/// `v = E;` and its value.
fn set(s: &S) -> Option<(String, String)> {
    let S::Line(t) = s else { return None };
    let t = cs(t);
    let m = re(r"([A-Za-z_]\w*)\s*=(?!=)\s*([^;]*?)\s*;\Z").match_at(&t, 0)?;
    Some((st(&t[m[2]?..m[3]?]), st(&t[m[4]?..m[5]?])))
}

fn mentions(code: &[S], name: &str) -> usize {
    let count = |t: &str| re(&format!(r"\b{name}\b")).find_all(&cs(t)).len();
    code.iter().map(|s| match s {
        S::Line(t) => count(t),
        S::If(c, a, b) => count(c) + mentions(a, name) + mentions(b, name),
        S::While(c, a) | S::Do(a, c) => count(c) + mentions(a, name),
        S::For(c, d, a) => count(c) + count(d) + mentions(a, name),
        _ => 0,
    }).sum()
}

/// Each loop with its test inside (`while (1) { if (c) { .. } else { break; } }`), a cursor stepped beside the counter computed
/// from it at the top (`p = T + i * K;`), and a bound read once from a global read in the test. True when a loop had both.
fn walked(code: &mut Vec<S>, locals: &BTreeSet<String>) -> bool {
    let whole = code.clone();
    let cursors = cursors(code, &whole, locals);
    cursors && {
        inside(code);
        true
    }
}

fn cursors(code: &mut Vec<S>, whole: &[S], locals: &BTreeSet<String>) -> bool {
    let mut any = false;
    let mut k = 0;
    while k < code.len() {
        // steps at the foot of a loop that only comes round there
        let mut as_while = None;
        if let S::While(c, a) = &code[k] {
            let steps = a.iter().rev().take_while(|s| matches!(s, S::Line(t) if re(r"[A-Za-z_]\w*\s*(?:\+=[^;]*|\+\+);\Z").match_at(&cs(t), 0).is_some())).count();
            if c != "1" && steps > 1 && !goes_on(a) {
                let text: Vec<String> = a[a.len() - steps..].iter().map(|s| if let S::Line(t) = s { t.trim_end_matches(';').to_string() } else { String::new() }).collect();
                as_while = Some(code[k].clone());
                code[k] = S::For(c.clone(), text.join(", "), a[..a.len() - steps].to_vec());
            }
        }
        match &mut code[k] {
            S::If(_, a, b) => {
                any |= cursors(a, whole, locals);
                any |= cursors(b, whole, locals);
            }
            S::While(_, a) | S::Do(a, _) => any |= cursors(a, whole, locals),
            S::For(c, steps, a) => {
                any |= cursors(a, whole, locals);
                let (mut c, steps, mut a) = (c.clone(), steps.clone(), a.clone());
                let mut kept: Vec<String> = vec![];
                let mut moved: Vec<(String, String)> = vec![];
                let parts: Vec<String> = steps.split(", ").map(str::to_string).collect();
                let step = |t: &str| {
                    let t = cs(t);
                    let m = re(r"([A-Za-z_]\w*)\s*(?:\+=\s*(0x[0-9A-Fa-f]+|\d+)|\+\+)\Z").match_at(&t, 0)?;
                    Some((st(&t[m[2]?..m[3]?]), m[4].map_or("1".to_string(), |p| st(&t[p..m[5].unwrap()]))))
                };
                // what is set in the run of lines before the loop
                let from = (0..k).rev().take_while(|&n| set(&code[n]).is_some()).last().unwrap_or(k);
                let before = |v: &str| (from..k).rev().find_map(|n| set(&code[n]).filter(|s| s.0 == v).map(|s| (n, s.1)));
                let counter = parts.iter().filter_map(|t| step(t)).find(|(v, by)| by == "1" && before(v).is_some_and(|b| b.1 == "0") && re(&format!(r"\b{v}\b")).search(&cs(&c), 0).is_some());
                let mut gone: BTreeSet<usize> = BTreeSet::new();
                for t in &parts {
                    let one = step(t).filter(|(v, _)| locals.contains(v) && counter.as_ref().is_some_and(|c| c.0 != *v));
                    let base = one.as_ref().and_then(|(v, _)| before(v)).filter(|b| re(r"&?[A-Za-z_]\w*\Z").match_at(&cs(&b.1), 0).is_some());
                    match (one, base, &counter) {
                        // read in this loop only: its set, its step and the uses here are all there is
                        (Some((v, by)), Some((n, base)), Some((i, _))) if mentions(whole, &v) == mentions(&a, &v) + 2 => {
                            gone.insert(n);
                            moved.push((v, if by == "1" { format!("{base} + {i}") } else { format!("{base} + {i} * {by}") }));
                        }
                        _ => kept.push(t.clone()),
                    }
                }
                if moved.is_empty() {
                    if let Some(was) = as_while {
                        code[k] = was;
                        k += 1;
                        continue;
                    }
                } else {
                    any = true;
                    a.splice(..0, moved.into_iter().map(|(v, e)| S::Line(format!("{v} = {e};"))));
                    for n in from..k {
                        let Some((v, e)) = set(&code[n]) else { continue };
                        let named = re(&format!(r"\b{v}\b"));
                        let global = !locals.contains(&e) && re(r"[A-Za-z_]\w*\Z").match_at(&cs(&e), 0).is_some();
                        if global && locals.contains(&v) && mentions(whole, &v) == 2 && named.find_all(&cs(&c)).len() == 1 {
                            let t = cs(&c);
                            let m = named.search(&t, 0).unwrap();
                            c = format!("{}{e}{}", st(&t[..m[0].unwrap()]), st(&t[m[1].unwrap()..]));
                            gone.insert(n);
                        }
                    }
                }
                code[k] = S::For(c, kept.join(", "), a);
                for n in gone.into_iter().rev() {
                    code.remove(n);
                    k -= 1;
                }
            }
            _ => {}
        }
        k += 1;
    }
    any
}

/// Loops that test at their head, with the test and its way out in the body.
fn inside(code: &mut [S]) {
    for s in code.iter_mut() {
        match s {
            S::If(_, a, b) => {
                inside(a);
                inside(b);
            }
            S::Do(a, _) => inside(a),
            S::While(c, a) if c != "1" => {
                inside(a);
                *s = S::While("1".into(), vec![S::If(c.clone(), std::mem::take(a), vec![S::Break])]);
            }
            S::For(c, steps, a) if !c.is_empty() && !goes_on(a) => {
                inside(a);
                let mut body = std::mem::take(a);
                body.extend(steps.split(", ").filter(|t| !t.is_empty()).map(|t| S::Line(format!("{t};"))));
                *s = S::While("1".into(), vec![S::If(c.clone(), body, vec![S::Break])]);
            }
            S::While(_, a) | S::For(_, _, a) => inside(a),
            _ => {}
        }
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "gotos_only_draft_structured.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| st(&t)).collect()
    }

    #[test]
    fn a_loop_entered_at_its_two_part_test() {
        let out = run("void f(u8 *s, s32 wide, s32 step) {\n    s32 i;\n    s32 x;\n\n    x = 0;\n    i = 0;\n    goto loop_9;\nblock_2:\n    if (s[i + 1] == 0) {\n        goto block_11;\n    }\nblock_3:\n    if (s[i] != 32) {\n        goto block_5;\n    }\n    x += 4;\n    goto block_8;\nblock_5:\n    draw(s[i]);\nblock_8:\n    i += step;\nloop_9:\n    if (s[i] != 0) {\n        goto block_3;\n    }\n    if (wide != 0) {\n        goto block_2;\n    }\nblock_11:\n    return;\n}\n");
        assert!(out.len() >= 2, "{out:?}");
        assert!(out[0].ends_with("    i = 0;\n    for (; s[i] != 0 || (wide != 0 && s[i + 1] != 0); i += step) {\n        if (s[i] == 32) {\n            x += 4;\n            continue;\n        }\n        draw(s[i]);\n    }\n}\n"), "{}", out[0]);
        assert!(out.last().unwrap().ends_with("    while (s[i] != 0 || (wide != 0 && s[i + 1] != 0)) {\n        if (s[i] == 32) {\n            x += 4;\n        } else {\n            draw(s[i]);\n        }\n        i += step;\n    }\n}\n"), "{out:?}");
    }

    #[test]
    fn a_retry_into_a_cycle_keeps_its_gotos() {
        let out = run("s32 f(s32 *p, s32 k) {\n    s32 n;\n\n    n = 0;\n    if (k < 0) {\n        goto block_3;\n    }\n    n = k;\n    if (n > 4) {\n        goto block_4;\n    }\nblock_3:\n    n = 7;\nblock_4:\n    if (g(n) == 0) {\n        goto block_3;\n    }\n    return n;\n}\n");
        assert!(!out.is_empty());
        assert_eq!(out[0].matches("goto").count(), 2, "{}", out[0]);
        assert_eq!(out[0].matches("g(n)").count(), 1);
    }

    #[test]
    fn a_wait_loop_entered_past_its_first_read() {
        let out = run("void f(s32 a) {\n    s32 t;\n\n    t = a + 1;\n    if (!(a & 8)) {\n        goto block_6;\n    }\n    if (a == 0x200) {\n        goto block_6;\n    }\n    recv(0);\nblock_5:\n    recv(1);\nblock_6:\n    if (now(t) < 2) {\n        goto block_5;\n    }\n    swap();\n    return;\n}\n");
        assert!(out[0].ends_with("    if (a & 8 && a != 0x200) {\n        recv(0);\n    block_5:\n        recv(1);\n    }\n    if (now(t) < 2) {\n        goto block_5;\n    }\n    swap();\n}\n"), "{}", out[0]);
    }

    #[test]
    fn a_loop_whose_test_was_copied_into_the_block_before_it() {
        let out = run("void f(u32 n) {\n    u32 i;\n    s32 v;\n\n    i = 0;\n    if (n == 0) {\n        goto block_5;\n    }\nloop_2:\n    g(i);\n    i += 1;\n    if (i < n) {\n        goto loop_2;\n    }\n    v = i < 7U;\n    goto block_6;\nblock_4:\n    h(i);\n    i += 1;\nblock_5:\n    v = i < 7U;\nblock_6:\n    if (v != 0) {\n        goto block_4;\n    }\n    done();\n    return;\n}\n");
        assert!(out[0].ends_with("    i = 0;\n    if (n != 0) {\n        do {\n            g(i);\n            i += 1;\n        } while (i < n);\n    }\n    while (i < 7U) {\n        h(i);\n        i += 1;\n    }\n    done();\n}\n"), "{}", out[0]);
    }

    #[test]
    fn a_goto_walk_inside_arms_with_its_test_and_cursor_in_the_body() {
        let out = run("s32 f(s32 a) {\n    s32 n;\n    char *p;\n    s32 same;\n    s32 j;\n    s32 i;\n    s32 r;\n    void *e;\n\n    i = 0;\n    for (;;) {\n        if (i < 0xF) {\n            e = get(a, i);\n            if (blank(e) == 0) {\n                n = COUNT;\n                j = 0;\n                p = TABLE;\nloop_6:\n                same = 0;\n                if (j < n) {\n                    do {\n                        same = equal(e, p + 8);\n                    } while (0);\n                    if (same == 0) {\n                        p += 0x1C4;\n                        j += 1;\n                        goto loop_6;\n                    }\n                    r = 1;\n                } else {\n                    i += 1;\n                    continue;\n                }\n            } else {\n                goto block_12;\n            }\n        } else {\nblock_12:\n            r = 0;\n        }\n        break;\n    }\n    return r;\n}\n");
        assert!(out.iter().all(|t| !t.contains("goto") && !t.contains("same = ")), "{}", out[0]);
        assert!(out[0].contains("            j = 0;\n            while (1) {\n                if (j < COUNT) {\n                    p = TABLE + j * 0x1C4;\n                    if (equal(e, p + 8)) {\n                        return 1;\n                    }\n                    j += 1;\n                } else {\n                    break;\n                }\n            }\n"), "{}", out[0]);
    }

    #[test]
    fn an_assignment_in_a_test_keeps_its_parentheses() {
        let out = run("s32 f(s32 a, s32 *p) {\n    s32 v;\n\n    if ((a != 0) || (v = *p, (v == 0))) {\nloop_1:\n        if (g(a) == 0) {\n            goto loop_1;\n        }\n    }\n    return 0;\n}\n");
        assert!(out[0].contains("if (a != 0 || (v = *p, (v == 0))) {"), "{}", out[0]);
        assert_eq!(opposite("v = a == 0"), "!(v = a == 0)");
        assert_eq!(both("a <= b", "&&", "v <<= 1"), "a <= b && (v <<= 1)");
    }

    #[test]
    fn a_structured_draft_is_left() {
        assert!(run("void f(s32 a) {\n    while (a) {\n        if (a == 1) { break; }\n        a--;\n    }\n}\n").is_empty());
    }
}
