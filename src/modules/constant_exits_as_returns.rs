//! Rust-only repair: every way out of a function that ends in a known constant written as its own `return`, with the
//! failures first and a `switch`'s common result after it.
//!
//! ```text
//! if ((a == 0) == 0) {                          if (a == 0) {
//!     switch (kind) {                               return 0;
//!     case 1:                                   }
//!         p->t = 6;                             switch (kind) {
//!         if (load(a) != 0) {                   case 1:
//!             p->n = 0;                             p->t = 6;
//!             return 1;                             if (load(a) == 0) {
//!         }                                             return 0;
//!         goto block_31;                 ->         }
//!     case 2:                                       p->n = 0;
//!         v = 0;                                    break;
//!         if (load(a) != 0) {                   case 2:
//!             p->n = 1;                             if (load(a) == 0) {
//!     default:                                          return 0;
//!             v = 1;                                }
//!         }                                         p->n = 1;
//!         return v;                                 break;
//!     }                                         }
//! } else {                                      return 1;
//! block_31:
//!     return 0;
//! }
//! ```
//!
//! A status function's arms all leave through two or three blocks, so m2c draws them as gotos into one arm, a carried
//! result and a `default:` inside another case. Each jump, end of an arm and `return v;` is followed here over the
//! statements that only move control or set a local to a constant (and at most two stores of such a local: `p->state = v;`):
//! where that ends in a `return` of a constant, the return stands there instead. Then an arm that goes on
//! is taken out of its `if`, the short way out first, and in a `switch` the result most arms share is a `break` to one
//! `return` after it. The steps score worse than the draft one at a time, since GCC's layout follows the blocks. No rule can
//! say it: what a jump ends in is read along the whole function's paths, and each arm is a block of any depth.
use super::c_tree::*;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "constant_exits_as_returns",
    families: &["constant_exits_as_returns"],
    needs: &["source", "name", "header"],
    order: 96,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Known = BTreeMap<String, E>;

const FAMILY: &str = "constant_exits_as_returns";

/// `!e` with an ordering negated whole: the trees carry no types, and for a float `!(a < b)` is true of a NaN where
/// `a >= b` is not. A compiler folds the two alike for integers.
fn not(e: &E) -> E {
    match e {
        E::Bin("<" | "<=" | ">" | ">=", ..) => un("!", e.clone()),
        E::Bin("&&", a, b) => bin("||", not(a), not(b)),
        E::Bin("||", a, b) => bin("&&", not(a), not(b)),
        _ => super::c_tree::not(e),
    }
}
/// Statements of its own a way out may carry: the stores of a joined tail.
const CARRIED: usize = 2;

/// The function as a list of steps, for following a path.
enum Op {
    Set(String, E),
    Store(E),
    Jump(usize),
    Ret(Option<E>),
    /// A test, a call, or anything else a way out must not run.
    Stop,
}

#[derive(Default)]
struct Flat {
    ops: Vec<Op>,
    labels: BTreeMap<String, usize>,
    gotos: Vec<(usize, String)>,
    /// Where the path goes on after each statement list, in the order `rewrite` meets them.
    ends: Vec<usize>,
}

struct Way<'a> {
    locals: &'a BTreeSet<String>,
    /// Where `break` and `continue` lead: filled in when the statement is done.
    breaks: Vec<Vec<usize>>,
    continues: Vec<Vec<usize>>,
}

fn has_call(e: &E) -> bool {
    let mut any = false;
    walk(e, &mut |x| any |= matches!(x, E::Call(..) | E::Asg(..) | E::Post(..) | E::Un("++" | "--", _)));
    any
}

fn constant(e: &E) -> bool {
    match e {
        E::Num(..) | E::Flt(_) => true,
        E::Un("-", a) | E::Cast(_, a) => constant(a),
        _ => false,
    }
}

impl Flat {
    fn list(&mut self, body: &[S], w: &mut Way) {
        let id = self.ends.len();
        self.ends.push(0);
        for s in body {
            self.one(s, w);
        }
        self.ends[id] = self.ops.len();
    }

    fn jump(&mut self) -> usize {
        self.ops.push(Op::Jump(usize::MAX));
        self.ops.len() - 1
    }

    fn land(&mut self, from: &[usize]) {
        let here = self.ops.len();
        for &f in from {
            self.ops[f] = Op::Jump(here);
        }
    }

    fn one(&mut self, s: &S, w: &mut Way) {
        match s {
            S::Expr(E::Asg("=", a, v)) => match &**a {
                E::Id(n) if w.locals.contains(n) && constant(v) => self.ops.push(Op::Set(n.clone(), (**v).clone())),
                E::Id(n) if w.locals.contains(n) => self.ops.push(Op::Stop),
                _ if !has_call(a) && !has_call(v) => self.ops.push(Op::Store(E::Asg("=", a.clone(), v.clone()))),
                _ => self.ops.push(Op::Stop),
            },
            S::Expr(_) | S::Raw(_) => self.ops.push(Op::Stop),
            S::Decl(v) => {
                if v.iter().any(|v| v.init.is_some()) {
                    self.ops.push(Op::Stop);
                }
            }
            S::If(_, a, b) => {
                self.ops.push(Op::Stop);
                self.list(a, w);
                let over = self.jump();
                self.list(b, w);
                self.land(&[over]);
            }
            S::Loop(b) | S::While(_, b) | S::Do(b, _) | S::For(_, _, _, b) => {
                let top = self.ops.len();
                self.ops.push(Op::Stop);
                w.breaks.push(vec![]);
                w.continues.push(vec![]);
                self.list(b, w);
                let on = w.continues.pop().unwrap();
                self.land(&on);
                self.ops.push(Op::Stop);
                self.ops.push(Op::Jump(top));
                let out = w.breaks.pop().unwrap();
                self.land(&out);
            }
            S::Switch(_, b) => {
                self.ops.push(Op::Stop);
                w.breaks.push(vec![]);
                self.list(b, w);
                let out = w.breaks.pop().unwrap();
                self.land(&out);
            }
            S::Block(b) => self.list(b, w),
            S::Case(_) | S::Default => {}
            S::Label(l) => {
                self.labels.insert(l.clone(), self.ops.len());
            }
            S::Goto(l) => {
                let at = self.jump();
                self.gotos.push((at, l.clone()));
            }
            S::Break | S::Continue => {
                let at = self.jump();
                let stack = if matches!(s, S::Break) { &mut w.breaks } else { &mut w.continues };
                if let Some(top) = stack.last_mut() {
                    top.push(at);
                }
            }
            S::Return(e) => self.ops.push(Op::Ret(e.clone())),
        }
    }

    /// What runs from `at` with these constants, when that is a few stores and a constant's `return`.
    fn way(&self, mut at: usize, known: &Known) -> Option<Vec<S>> {
        let mut known = known.clone();
        let mut out = vec![];
        let value = |e: &E, known: &Known| known.iter().fold(e.clone(), |e, (n, v)| subst(e, n, v));
        for _ in 0..64 {
            match self.ops.get(at)? {
                Op::Set(n, v) => {
                    known.insert(n.clone(), v.clone());
                    at += 1;
                }
                Op::Store(E::Asg(op, a, v)) => {
                    let new = value(v, &known);
                    if !constant(&new) || out.len() == CARRIED {
                        return None;
                    }
                    out.push(S::Expr(E::Asg(op, Box::new(value(a, &known)), Box::new(new))));
                    at += 1;
                }
                Op::Jump(to) => at = *to,
                Op::Ret(None) => {
                    out.push(S::Return(None));
                    return Some(out);
                }
                Op::Ret(Some(e)) => {
                    let e = value(e, &known);
                    if !constant(&e) {
                        return None;
                    }
                    out.push(S::Return(Some(e)));
                    return Some(out);
                }
                _ => return None,
            }
        }
        None
    }
}

fn ends(body: &[S]) -> bool {
    match body.last() {
        Some(S::Return(_) | S::Goto(_) | S::Break | S::Continue) => true,
        Some(S::If(_, a, b)) => ends(a) && ends(b),
        _ => false,
    }
}

/// Every local a statement may write.
fn written(s: &S, out: &mut BTreeSet<String>) {
    let one = std::slice::from_ref(s);
    each_expr(one, &mut |e| match e {
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) => {
            if let E::Id(n) = &**a {
                out.insert(n.clone());
            }
        }
        _ => {}
    });
}

fn has_entry(s: &S) -> bool {
    let mut any = false;
    each(std::slice::from_ref(s), &mut |x| any |= matches!(x, S::Label(_)));
    any
}

struct Rewrite<'a> {
    flat: &'a Flat,
    /// The next list's number, in the order `Flat::list` gave them.
    list: usize,
}

impl Rewrite<'_> {
    /// `body` with its ways out written where they are; `known` afterwards holds what a path that leaves its end knows.
    fn body(&mut self, body: &[S], known: &mut Known, arm: bool) -> Vec<S> {
        let id = self.list;
        self.list += 1;
        let mut out: Vec<S> = vec![];
        for s in body {
            match s {
                S::Goto(l) => match self.flat.labels.get(l).and_then(|&at| self.flat.way(at, known)) {
                    Some(way) => out.extend(way),
                    None => out.push(s.clone()),
                },
                S::Return(Some(e)) if !constant(e) => {
                    let e = known.iter().fold(e.clone(), |e, (n, v)| subst(e, n, v));
                    out.push(S::Return(Some(e)));
                }
                S::If(c, a, b) => {
                    let (mut ka, mut kb) = (known.clone(), known.clone());
                    let a = self.body(a, &mut ka, true);
                    let b = self.body(b, &mut kb, !b.is_empty());
                    let mut hit = BTreeSet::new();
                    written(s, &mut hit);
                    let over = |k: &Known, other: &Known| -> Known { k.iter().filter(|(n, v)| other.get(*n) == Some(v)).map(|(n, v)| (n.clone(), v.clone())).collect() };
                    *known = match (ends(&a), ends(&b)) {
                        (true, false) => kb,
                        (false, true) => ka,
                        _ => over(&ka, &kb),
                    };
                    // a jump into an arm brings other values to what follows, unless that arm never gets there
                    let enters = |list: &[S], new: &[S]| list.iter().any(has_entry) && !ends(new);
                    if let S::If(_, was_a, was_b) = s {
                        if enters(was_a, &a) || enters(was_b, &b) {
                            known.clear();
                        }
                    }
                    let mut call = false;
                    walk(c, &mut |e| if let E::Asg(..) = e { call = true });
                    if call {
                        known.retain(|n, _| !hit.contains(n));
                    }
                    out.push(S::If(c.clone(), a, b));
                }
                S::Label(_) | S::Case(_) | S::Default => {
                    known.clear();
                    out.push(s.clone());
                }
                S::Expr(e) => {
                    let mut hit = BTreeSet::new();
                    written(s, &mut hit);
                    known.retain(|n, _| !hit.contains(n));
                    if let E::Asg("=", a, v) = e {
                        if let (E::Id(n), true) = (&**a, constant(v)) {
                            known.insert(n.clone(), (**v).clone());
                        }
                    }
                    // `v = 3; L: p->t = v;`: the way that fell into a joined tail
                    out.push(match e {
                        E::Asg("=", a, v) if !matches!(**a, E::Id(_)) => match &**v {
                            E::Id(n) if known.contains_key(n) => S::Expr(E::Asg("=", a.clone(), Box::new(known[n].clone()))),
                            _ => s.clone(),
                        },
                        _ => s.clone(),
                    });
                }
                S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) | S::Switch(..) | S::Block(_) => {
                    let mut hit = BTreeSet::new();
                    written(s, &mut hit);
                    known.retain(|n, _| !hit.contains(n));
                    let mut new = s.clone();
                    for b in bodies_mut(&mut new) {
                        let mut inner = if matches!(s, S::Switch(..)) { Known::new() } else { known.clone() };
                        *b = self.body(b, &mut inner, matches!(s, S::Switch(..)));
                    }
                    if has_entry(s) {
                        known.clear();
                    }
                    out.push(new);
                }
                _ => out.push(s.clone()),
            }
        }
        if arm && !ends(&out) {
            if let Some(way) = self.flat.way(self.flat.ends[id], known) {
                out.extend(way);
            }
        }
        out
    }
}

/// `case` and `default` labels inside an `if` of a switch's arm, where they only lead out: arms of their own at its end.
fn lift_labels(body: &mut Vec<S>, starts: &BTreeMap<String, Vec<S>>) {
    for s in body.iter_mut() {
        if let S::Switch(_, arms) = s {
            let mut lifted = vec![];
            fn take(list: &mut Vec<S>, out: &mut Vec<String>) {
                for s in list.iter_mut() {
                    if !matches!(s, S::Switch(..)) {
                        for b in bodies_mut(s) {
                            let mut keep = vec![];
                            for x in std::mem::take(b) {
                                match &x {
                                    S::Case(e) => out.push(format!("case {}", show(e))),
                                    S::Default => out.push("default".into()),
                                    _ => {
                                        keep.push(x);
                                        continue;
                                    }
                                }
                            }
                            *b = keep;
                            take(b, out);
                        }
                    }
                }
            }
            let mut probe = arms.clone();
            take(&mut probe, &mut lifted);
            if !lifted.is_empty() && lifted.iter().all(|l| starts.contains_key(l)) {
                *arms = probe;
                for l in lifted {
                    if !ends(arms) {
                        arms.push(S::Break);
                    }
                    arms.push(label_of(&l));
                    arms.extend(starts[&l].clone());
                }
            }
        }
        for b in bodies_mut(s) {
            lift_labels(b, starts);
        }
    }
}

fn label_of(l: &str) -> S {
    match l.strip_prefix("case ") {
        Some(e) => S::Case(E::Id(e.to_string())),
        None => S::Default,
    }
}

/// What the `case` and `default` labels that stand inside an `if` lead to, when that is a way out.
fn inner_ways(body: &[S], flat: &Flat) -> BTreeMap<String, Vec<S>> {
    // the address of a label is that of the C label beside it; without one the statements after it are read here
    let mut out = BTreeMap::new();
    each(body, &mut |s| {
        if let S::If(_, a, b) = s {
            for list in [a, b] {
                for (k, x) in list.iter().enumerate() {
                    let l = match x {
                        S::Case(e) => format!("case {}", show(e)),
                        S::Default => "default".to_string(),
                        _ => continue,
                    };
                    let after = list[k + 1..].iter().find_map(|x| match x {
                        S::Case(_) | S::Default => None,
                        S::Label(l) => Some(Some(l.clone())),
                        _ => Some(None),
                    });
                    if let Some(Some(way)) = after.map(|l| l.and_then(|l| flat.way(*flat.labels.get(&l)?, &Known::new()))) {
                        out.insert(l, way);
                    }
                }
            }
        }
    });
    out
}

/// Labels nothing jumps to, and what no path reaches any more, dropped.
fn clean(body: &mut Vec<S>) {
    loop {
        let mut used = BTreeSet::new();
        each(body, &mut |s| {
            if let S::Goto(l) = s {
                used.insert(l.clone());
            }
        });
        let before = body.clone();
        prune(body, &used);
        if *body == before {
            return;
        }
    }
}

fn enters(s: &S) -> bool {
    let mut any = false;
    each(std::slice::from_ref(s), &mut |x| any |= matches!(x, S::Label(_) | S::Case(_) | S::Default));
    any
}

fn prune(body: &mut Vec<S>, used: &BTreeSet<String>) {
    body.retain(|s| !matches!(s, S::Label(l) if !used.contains(l)));
    let mut out: Vec<S> = vec![];
    for s in std::mem::take(body) {
        if ends(&out) && !enters(&s) {
            continue;
        }
        out.push(s);
    }
    for s in out.iter_mut() {
        for b in bodies_mut(s) {
            prune(b, used);
        }
        if let S::If(c, a, b) = s {
            if a.is_empty() && !b.is_empty() {
                *c = not(c);
                std::mem::swap(a, b);
            }
        }
    }
    *body = out;
}

/// A way out: nothing but its stores and a `return`.
fn short(body: &[S]) -> bool {
    matches!(body.last(), Some(S::Return(_))) && body.len() <= 1 + CARRIED && body[..body.len() - 1].iter().all(|s| matches!(s, S::Expr(_)))
}

/// `if (c) { LONG } SHORT` as `if (!c) { SHORT } LONG`, and an arm after a short one out of its `else`.
fn open(body: &mut Vec<S>) {
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            open(b);
        }
    }
    let mut k = 0;
    while k < body.len() {
        let rest = body.len() - k - 1;
        let S::If(c, a, b) = &body[k] else {
            k += 1;
            continue;
        };
        let (c, a, b) = (c.clone(), a.clone(), b.clone());
        // up to the next `case`: what the arm's end runs into
        let until = body[k + 1..].iter().position(|s| matches!(s, S::Case(_) | S::Default)).unwrap_or(rest);
        let after = &body[k + 1..k + 1 + until];
        let (test, first, then, dropped) = if b.is_empty() && ends(&a) && short(after) && a.len() > after.len() {
            (not(&c), after.to_vec(), a, until)
        } else if short(&b) && a.len() > b.len() {
            (not(&c), b, a, 0)
        } else if short(&a) && !b.is_empty() {
            (c, a, b, 0)
        } else {
            k += 1;
            continue;
        };
        let mut new = vec![S::If(test, first, vec![])];
        new.extend(then);
        body.splice(k..k + 1 + dropped, new);
        k += 1;
    }
}

/// The result most arms of a switch leave with, as `break` and one way out after it.
fn common_break(body: &mut Vec<S>) -> bool {
    let mut any = false;
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            any |= common_break(b);
        }
    }
    let Some(at) = body.iter().position(|s| matches!(s, S::Switch(..))) else { return any };
    let after = body[at + 1..].to_vec();
    if !after.is_empty() && !short(&after) {
        return any;
    }
    let S::Switch(_, arms) = &mut body[at] else { return any };
    // a `break` of its own already leads to what follows
    let mut own = false;
    each(arms, &mut |s| own |= matches!(s, S::Break));
    let is_head = |s: &S| matches!(s, S::Case(_) | S::Default);
    let mut tails: Vec<(usize, S)> = vec![];
    for k in 0..arms.len() {
        if matches!(arms[k], S::Return(_)) && arms.get(k + 1).map_or(true, is_head) {
            tails.push((k, arms[k].clone()));
        }
    }
    let default = tails.iter().find(|(k, _)| arms[..*k].iter().rposition(is_head).is_some_and(|h| h + 1 == *k && matches!(arms[h], S::Default))).map(|t| t.1.clone());
    let falls = after.last().cloned();
    let has_default = arms.iter().any(|s| matches!(s, S::Default));
    let result = match (&falls, default) {
        (Some(r), None) if after.len() == 1 => r.clone(),
        (Some(r), Some(d)) if after.len() == 1 && (own && *r == d || !own) => d,
        (None, Some(d)) if !own => d,
        (None, None) if !own && !has_default => match tails.iter().max_by_key(|t| tails.iter().filter(|o| o.1 == t.1).count()) {
            Some(t) => t.1.clone(),
            None => return any,
        },
        _ => return any,
    };
    if tails.iter().filter(|t| t.1 == result).count() < 2 {
        return any;
    }
    for (k, r) in &tails {
        if *r == result {
            arms[*k] = S::Break;
        }
    }
    // a `default:` that is only that result
    if let Some(d) = arms.iter().position(|s| matches!(s, S::Default)) {
        if arms.get(d + 1) == Some(&S::Break) && (d == 0 || ends(&arms[..d])) {
            arms.drain(d..d + 2);
        }
    }
    body.truncate(at + 1);
    body.push(result);
    true
}

/// `L: if (c) { ..; goto L; }` as `while (c) { .. }`, when that is the label's only jump.
fn retry_loops(body: &mut Vec<S>) {
    let mut jumps: Vec<String> = vec![];
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            jumps.push(l.clone());
        }
    });
    fn inner(body: &mut Vec<S>, jumps: &[String]) {
        for s in body.iter_mut() {
            for b in bodies_mut(s) {
                inner(b, jumps);
            }
        }
        for k in 0..body.len().saturating_sub(1) {
            let S::Label(l) = &body[k] else { continue };
            let l = l.clone();
            if jumps.iter().filter(|j| **j == l).count() != 1 {
                continue;
            }
            if let S::If(c, a, b) = &body[k + 1] {
                let mut free = true;
                each(a, &mut |s| free &= !matches!(s, S::Break | S::Continue));
                if b.is_empty() && free && a.last() == Some(&S::Goto(l.clone())) {
                    let new = S::While(c.clone(), a[..a.len() - 1].to_vec());
                    body.splice(k..k + 2, [new]);
                    return inner(body, jumps);
                }
            }
        }
    }
    inner(body, &jumps);
}

/// Constants set to a local nothing reads, and its declaration.
fn unread(body: &mut Vec<S>, locals: &BTreeSet<String>) {
    for n in locals {
        let mut reads = 0;
        let mut sets = 0;
        each_expr(body, &mut |e| reads += matches!(e, E::Id(x) if x == n) as usize);
        each(body, &mut |s| sets += matches!(s, S::Expr(E::Asg("=", a, v)) if **a == E::Id(n.clone()) && constant(v)) as usize);
        if reads != sets {
            continue;
        }
        fn drop_sets(body: &mut Vec<S>, n: &str) {
            body.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(x) if x == n)));
            for s in body.iter_mut() {
                for b in bodies_mut(s) {
                    drop_sets(b, n);
                }
            }
        }
        if sets > 0 {
            drop_sets(body, n);
        }
        for s in body.iter_mut() {
            if let S::Decl(v) = s {
                v.retain(|v| v.name != *n || v.init.is_some());
            }
        }
        body.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
    }
}

fn count(body: &[S], f: fn(&S) -> bool) -> usize {
    let mut n = 0;
    each(body, &mut |s| n += f(s) as usize);
    n
}

/// `body` with every way out that ends in a constant written where it is, and the labels nothing needs any more gone.
fn written_out(from: &[S], locals: &BTreeSet<String>, void: bool) -> Option<Vec<S>> {
    let mut flat = Flat::default();
    let mut w = Way { locals, breaks: vec![], continues: vec![] };
    flat.list(from, &mut w);
    for (at, l) in std::mem::take(&mut flat.gotos) {
        flat.ops[at] = Op::Jump(*flat.labels.get(&l)?);
    }
    if void {
        // a function that returns nothing ends without saying so
        flat.ops.push(Op::Ret(None));
    }
    let mut body = Rewrite { flat: &flat, list: 0 }.body(from, &mut Known::new(), true);
    lift_labels(&mut body, &inner_ways(from, &flat));
    clean(&mut body);
    Some(body)
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(&'static str, Text)> {
    let name: String = name.iter().collect();
    let Some(part) = super::integer_repair_support::view(source, &cs(&name)) else { return vec![] };
    // nothing to do without a jump, a carried result or a shared tail
    let text: String = part.clean[part.opening..part.end].iter().collect();
    if !text.contains("goto ") {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    if !unit.local.is_empty() || !unit.unnamed.is_empty() && text.contains("struct {") {
        return vec![];
    }
    let mut locals = BTreeSet::new();
    each(&func.body, &mut |s| {
        if let S::Decl(v) = s {
            locals.extend(v.iter().filter(|v| v.ty.dims.is_empty() && v.storage != "static").map(|v| v.name.clone()));
        }
    });
    let mut taken = BTreeSet::new();
    each_expr(&func.body, &mut |e| {
        if let E::Un("&", a) = e {
            if let E::Id(n) = &**a {
                taken.insert(n.clone());
            }
        }
    });
    locals.retain(|n| !taken.contains(n));

    let void = func.ret == Ty::of("void");
    let Some(mut body) = written_out(&func.body, &locals, void) else { return vec![] };
    let jumps = |b: &[S]| count(b, |s| matches!(s, S::Goto(_)));
    if jumps(&func.body) <= jumps(&body) {
        return vec![];
    }
    // without the labels, what falls into a joined tail has one value there too
    body = written_out(&body, &locals, void).unwrap_or(body);
    let returned = body.clone();
    open(&mut body);
    clean(&mut body);
    let opened = body.clone();
    common_break(&mut body);
    open(&mut body);
    clean(&mut body);
    let mut looped = returned.clone();
    retry_loops(&mut looped);
    open(&mut looped);
    clean(&mut looped);
    common_break(&mut looped);
    // the switch ends in a way out now, so what holds it opens too
    open(&mut looped);
    clean(&mut looped);
    let mut out: Vec<(&'static str, Text)> = vec![];
    for mut b in [looped, body, opened, returned] {
        unread(&mut b, &locals);
        if b.last() == Some(&S::Return(None)) {
            b.pop();
        }
        let mut t: String = source[..part.opening].iter().collect();
        t.push_str("{\n");
        let decls = b.iter().take_while(|s| matches!(s, S::Decl(_))).count();
        print(&b[..decls], 1, &mut t);
        if decls > 0 {
            t.push('\n');
        }
        print(&b[decls..], 1, &mut t);
        t.push('}');
        t.extend(&source[func.end..]);
        let t = cs(&t);
        if !out.iter().any(|x| x.1 == t) {
            out.push((FAMILY, t));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "constant_exits_as_returns.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, x)| tuple(&[s(&cs(f)), s(x)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const STATUS: &str = "s32 load(s32, s32 *);\ns32 f(s32 *p, s32 a, s32 kind) {\n    s32 v;\n\n    if (((a == 0) | (p == 0)) == 0) {\n        switch (kind) {\n        case 1:\n            p[0] = 6;\n            if (load(a, p) != 0) {\n                p[1] = 0;\n                p[2] = 3;\n                return 1;\n            }\n            goto block_31;\n        case 2:\n            v = 0;\n            p[0] = 7;\n            if (load(a, p) != 0) {\n                p[1] = 1;\n                p[2] = 4;\n        default:\nblock_33:\n                v = 1;\n            }\n            return v;\n        case 3:\n            if (load(a, p) != 0) {\n                p[1] = 9;\n                p[2] = 5;\n                goto block_33;\n            }\n            goto block_31;\n        }\n    } else {\nblock_31:\n        return 0;\n    }\n}\n";

    #[test]
    fn arms_leave_early_and_the_common_result_follows_the_switch() {
        let out = run(STATUS);
        let t = &out[0];
        assert!(!t.contains("goto") && !t.contains("default") && !t.contains("s32 v;"), "{t}");
        assert!(t.contains("    if (((a == 0) | (p == 0)) != 0) {\n        return 0;\n    }\n    switch (kind) {"), "{t}");
        assert!(t.contains("        p[0] = 7;\n        if (load(a, p) == 0) {\n            return 0;\n        }\n        p[1] = 1;\n        p[2] = 4;\n        break;"), "{t}");
        assert!(t.ends_with("        break;\n    }\n    return 1;\n}\n"), "{t}");
        assert!(out.iter().any(|t| t.contains("p[2] = 3;\n            return 1;")), "{out:?}");
    }

    #[test]
    fn a_status_stored_at_one_tail_is_stored_on_each_way_out() {
        let t = &run("void g(s32 *);\ns32 h(s32 *);\nvoid f(s32 *p, s32 a) {\n    s32 v;\n\n    if (h(p) != 0) {\n        v = 2;\n        goto block_9;\n    }\n    g(p);\n    if (a == 0) {\n        v = 3;\nblock_9:\n        p[0] = v;\n        return;\n    }\n    g(p);\n    p[1] = 1;\n}\n")[0];
        assert!(t.contains("if (h(p) != 0) {\n        p[0] = 2;\n        return;\n    }\n") && t.contains("p[0] = 3;\n        return;") && !t.contains("s32 v;"), "{t}");
    }

    #[test]
    fn an_ordering_is_negated_whole_so_that_a_nan_takes_the_same_way() {
        let t = &run("void f(f32 *p, f32 a) {\n    if (!(a < p[0])) {\n        if (p[1] < a) {\n            goto block_3;\n        }\n    } else {\nblock_3:\n        p[2] = 1.0f;\n    }\n}\n");
        assert!(t.iter().all(|t| !t.contains(">=") && !t.contains("<=")), "{t:?}");
    }

    #[test]
    fn a_retry_loop_is_a_while_and_a_way_out_that_calls_stays() {
        let t = &run("s32 h(s32 *);\ns32 f(s32 *p) {\n    if (h(p) != 0) {\n        p[1] = 2;\n        p[2] = 2;\nloop_2:\n        if (p[0] > 3) {\n            p[0] -= 1;\n            goto loop_2;\n        }\n        goto block_5;\n    }\n    if (h(p) == 0) {\nblock_5:\n        return 1;\n    }\n    return 0;\n}\n")[0];
        assert!(t.contains("while (p[0] > 3) {") && !t.contains("goto"), "{t}");
        assert!(run("s32 h(s32 *);\ns32 f(s32 *p) {\n    if (p[0]) {\n        goto block_5;\n    }\n    if (h(p) == 0) {\nblock_5:\n        h(p);\n        return 1;\n    }\n    return 0;\n}\n").is_empty());
    }

    #[test]
    fn a_status_carried_past_calls_to_one_store_is_stored_on_each_way_out() {
        let t = &run("s32 h(s32);\nvoid f(s32 *p, s32 a) {\n    s32 v;\n\n    if (a == 0) {\n        goto block_4;\n    }\n    v = 1;\n    if (h(1) != 0) {\n        v = 1;\n        if (h(2) == 0) {\n            goto done;\n        }\nblock_4:\n        v = 1;\n        if (h(3) == 0) {\n            goto done;\n        }\n        v = 3;\n    }\ndone:\n    p[0] = v;\n}\n")[0];
        assert!(t.contains("    if (h(3) == 0) {\n        p[0] = 1;\n        return;\n    }\n") && t.contains("p[0] = 3;") && !t.contains("s32 v;"), "{t}");
    }
}
