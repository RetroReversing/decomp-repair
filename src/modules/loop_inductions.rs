//! Induction variables of the loops of a `c_tree` body: every local that steps by a constant each time round becomes a
//! sum over one counter, and the loop a `for` when its first pass is certain. For `typed_record_loops`.
use super::c_tree::*;
use super::loop_search::{found_below, read_in_search};
use super::loop_tree::*;
use super::loop_types::*;
use std::collections::{BTreeMap, BTreeSet};

type Steps = BTreeMap<String, i64>;

pub fn gcd(a: i64, b: i64) -> i64 {
    if b == 0 {
        a.abs()
    } else {
        gcd(b, a % b)
    }
}

// --- pointer units ---

/// The immediates the target's `addiu` adds to a register.
pub fn immediates(asm: &str) -> BTreeSet<i64> {
    let mut out = BTreeSet::new();
    for line in asm.lines() {
        let Some(at) = line.find("addiu") else { continue };
        let Some(last) = line[at..].rsplit(',').next() else { continue };
        let t = last.trim();
        let (neg, t) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
        if let Some(v) = number(t) {
            out.insert(if neg { -v } else { v });
        }
    }
    out
}

/// What each local is set to or stepped by.
pub fn assigned(body: &[S], cx: &Cx) -> BTreeMap<String, Vec<(bool, E)>> {
    let mut set: BTreeMap<String, Vec<(bool, E)>> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Asg(op, a, b) = e {
            if let E::Id(n) = &**a {
                if cx.is_local(n) {
                    set.entry(n.clone()).or_default().push((matches!(*op, "=" | "+=" | "-="), (**b).clone()));
                }
            }
        }
    });
    set
}

/// The largest number every value of `l` is a multiple of, as far as the assignments tell.
pub fn grain(l: &Lin, cx: &Cx, set: &BTreeMap<String, Vec<(bool, E)>>, depth: usize) -> i64 {
    let mut g = l.c.abs();
    for (a, k) in &l.t {
        let mut one = 1;
        if let (E::Id(n), true) = (a, depth > 0) {
            if let Some(v) = set.get(n) {
                one = 0;
                for (known, e) in v {
                    let l = cx.lin(e);
                    let l = Lin { t: l.t.iter().filter(|t| t.0 != *a).cloned().collect(), c: l.c };
                    one = gcd(one, if *known { grain(&l, cx, set, depth - 1) } else { 1 });
                }
            }
        }
        g = gcd(g, k * one);
    }
    g
}

/// m2c adds bytes to typed pointers (`s32 *p; p += 8` steps 8 bytes). Makes every such sum say what it means.
pub fn say_bytes(body: &mut Vec<S>, cx: &Cx, immediates: &BTreeSet<i64>) {
    let set = assigned(body, cx);
    let unit = |p: &E, n: &E, minus: bool| -> i64 {
        let z = cx.unit_of(p).unwrap_or(1);
        if z <= 1 {
            return z;
        }
        let l = cx.lin(n);
        // m2c counts from a symbol it has no type for in bytes
        let untyped = |a: &E| matches!(a, E::Un("&", a) if matches!(&**a, E::Id(s) if cx.unit.globals.get(s).map_or(false, |t| t.base == "M2C_UNK" && t.ptr == 0)));
        if matches!(p, E::Un(..) | E::Bin(..)) && cx.lin(p).t.iter().any(|(a, k)| *k == 1 && untyped(a)) {
            return match l.constant() {
                Some(k) if immediates.contains(&(k * z)) && !immediates.contains(&k) => z,
                _ => 1,
            };
        }
        // the target adds this very number, and never the number of bytes C would make of it (`&v->flags`, 15 bytes in)
        if let (Some(k), false) = (l.constant(), minus) {
            if k > 1 && k % z != 0 && immediates.contains(&k) && !immediates.contains(&(k * z)) {
                return 1;
            }
        }
        // an element m2c would have written `&arg2[x]`: a masked number it adds as it is counts bytes
        let named = |n: &str| ["arg", "var_", "temp_"].iter().any(|p| n.strip_prefix(p).map_or(false, |r| !r.is_empty()));
        let masked = |e: &E| matches!(e, E::Bin("&", _, _));
        if matches!(p, E::Id(n) if cx.is_local(n) && named(n)) && matches!(&l.t[..], [(a, 1)] if masked(a)) {
            return 1;
        }
        let g = grain(&l, cx, &set, 3);
        if g == 0 || g % z != 0 {
            return z;
        }
        if let Some(k) = l.constant() {
            let k = if minus { -k } else { k };
            let (bytes, units) = (immediates.contains(&k), immediates.contains(&(k * z)));
            if units && !bytes {
                return z;
            }
            let m2c = |n: &str| n.starts_with("var_") || n.starts_with("temp_") || n.starts_with("sp");
            if !bytes && matches!(p, E::Id(n) if cx.is_local(n) && !m2c(n)) {
                return z;
            }
        }
        1
    };
    fn go(e: E, cx: &Cx, unit: &dyn Fn(&E, &E, bool) -> i64) -> E {
        let is_ptr = |e: &E| cx.ty(e).map_or(false, |t| t.ptr > 0 || !t.dims.is_empty());
        let sum = |p: E, n: E, minus: bool| -> Option<E> {
            let z = cx.unit_of(&p)?;
            if z <= 1 || !is_ptr(&p) || is_ptr(&n) {
                return None;
            }
            let k = unit(&p, &n, minus);
            let t = cx.promoted(&p)?;
            let n = if k == 1 { n } else { cx.lin(&n).scale(k).show() };
            Some(cast(t, bin(if minus { "-" } else { "+" }, cast(Ty::to("s8"), p), n)))
        };
        let whole = match &e {
            E::Bin(op @ ("+" | "-"), a, b) => {
                if is_ptr(b) && *op == "+" {
                    sum((**b).clone(), (**a).clone(), false)
                } else {
                    sum((**a).clone(), (**b).clone(), *op == "-")
                }
            }
            E::Asg(op @ ("+=" | "-="), a, b) if matches!(**a, E::Id(_)) => {
                sum((**a).clone(), (**b).clone(), *op == "-=").map(|s| E::Asg("=", a.clone(), Box::new(s)))
            }
            _ => None,
        };
        map_kids(whole.unwrap_or(e), &mut |k| go(k, cx, unit))
    }
    let mut new = body.clone();
    map_body(&mut new, &mut |e| go(e, cx, &unit));
    *body = new;
}

// --- one loop ---

/// `x += c`, however it is written: the local and the bytes or units it moves.
pub fn step_of(s: &S, cx: &Cx) -> Option<(String, i64)> {
    let S::Expr(E::Asg(op, a, b)) = s else { return None };
    let E::Id(x) = &**a else { return None };
    let t = cx.vars.get(x)?;
    if !t.dims.is_empty() || cx.unit.plain(t).is_float() {
        return None;
    }
    let l = match *op {
        "+=" | "-=" => cx.lin(b).scale(cx.unit_of(a)? * if *op == "-=" { -1 } else { 1 }),
        "=" => cx.lin(b).add(&Lin::atom((**a).clone()), -1),
        _ => return None,
    };
    l.constant().filter(|c| *c != 0).map(|c| (x.clone(), c))
}

#[derive(Default)]
struct Exits {
    brk: Vec<Steps>,
    cont: Vec<Steps>,
    gone: Vec<(String, Steps)>,
}

/// Follows the steps through a loop's body. `f` rewrites a statement's own expressions with the steps taken so far.
struct Walk<'a> {
    cx: &'a Cx,
    vars: BTreeSet<String>,
    bad: BTreeSet<String>,
    out: Exits,
    /// Labels behind the walk: a jump to one is a loop it doesn't follow.
    passed: BTreeSet<String>,
    /// Something it can't follow.
    label: bool,
    /// How many gotos the function has to each label.
    jumped: &'a BTreeMap<String, usize>,
}

impl Walk<'_> {
    fn list(&mut self, body: &[S], st: Steps) -> Option<Steps> {
        let mut now = Some(st);
        for s in body {
            now = match (now, s) {
                (now, S::Label(l)) => self.meet(l, now),
                (Some(st), s) => self.one(s, st),
                (None, s) => {
                    // only a label inside brings control here
                    let mut inside = false;
                    each(std::slice::from_ref(s), &mut |s| inside |= matches!(s, S::Label(_)));
                    self.label |= inside;
                    None
                }
            };
        }
        now
    }
    /// The jumps down to a label, and what falls into it.
    fn meet(&mut self, l: &str, now: Option<Steps>) -> Option<Steps> {
        self.passed.insert(l.into());
        let (here, on): (Vec<_>, Vec<_>) = std::mem::take(&mut self.out.gone).into_iter().partition(|g| g.0 == l);
        self.out.gone = on;
        let mut all = here.into_iter().map(|g| g.1).chain(now);
        let first = all.next()?;
        for o in all {
            self.differ(&first, &o);
        }
        Some(first)
    }
    fn differ(&mut self, x: &Steps, y: &Steps) {
        let names: BTreeSet<_> = x.keys().chain(y.keys()).cloned().collect();
        for n in names {
            if x.get(&n).unwrap_or(&0) != y.get(&n).unwrap_or(&0) {
                self.bad.insert(n);
            }
        }
    }
    fn one(&mut self, s: &S, mut st: Steps) -> Option<Steps> {
        if let Some((x, c)) = step_of(s, self.cx) {
            if self.vars.contains(&x) {
                *st.entry(x).or_insert(0) += c;
                return Some(st);
            }
        }
        match s {
            S::Break => {
                self.out.brk.push(st);
                None
            }
            S::Continue => {
                self.out.cont.push(st);
                None
            }
            S::Return(_) => None,
            S::Goto(l) => {
                self.label |= self.passed.contains(l);
                self.out.gone.push((l.clone(), st));
                None
            }
            S::If(_, a, b) => {
                let (x, y) = (self.list(a, st.clone()), self.list(b, st));
                match (x, y) {
                    (Some(x), Some(y)) => {
                        self.differ(&x, &y);
                        Some(x)
                    }
                    (x, y) => x.or(y),
                }
            }
            S::Block(b) => self.list(b, st),
            S::Loop(b) | S::Do(b, _) => {
                self.bad.extend(writes(b).0);
                self.jumps(b, &st);
                // a label only the inner loop jumps to is its own affair
                each(b, &mut |s| {
                    if let S::Label(l) = s {
                        self.label |= jumps(b, l) != self.jumped.get(l).copied().unwrap_or(0);
                        self.out.gone.retain(|g| g.0 != *l);
                    }
                });
                if matches!(s, S::Loop(_)) && !breaks(b) {
                    return None;
                }
                Some(st)
            }
            S::Switch(_, b) => {
                self.bad.extend(writes(b).0);
                // (a label only the cases jump down to is followed)
                each(b, &mut |s| {
                    if let S::Label(l) = s {
                        self.label |= jumps(b, l) != self.jumped.get(l).copied().unwrap_or(0);
                    }
                });
                let out = std::mem::take(&mut self.out);
                let _ = self.list(b, st.clone());
                let inner = std::mem::replace(&mut self.out, out);
                self.out.cont.extend(inner.cont);
                self.out.gone.extend(inner.gone);
                Some(st)
            }
            S::Label(_) => {
                self.label = true;
                Some(st)
            }
            _ => Some(st),
        }
    }
    fn jumps(&mut self, b: &[S], st: &Steps) {
        each(b, &mut |s| {
            if let S::Goto(l) = s {
                self.out.gone.push((l.clone(), st.clone()));
            }
        });
    }
}

pub struct Loops<'a> {
    pub cx: &'a mut Cx,
    pub keep: Names,
    pub changed: usize,
    /// Loops left to look at.
    pub left: usize,
    pub taken: Names,
    /// Pointers that walk stay, one for each group that moves together, instead of an index.
    pub cursors: bool,
    /// And the ones with a known start are set in each pass: `p = &t[i];`. `made`: those.
    pub elements: bool,
    pub made: Names,
    /// How many gotos the function has to each label.
    pub jumped: BTreeMap<String, usize>,
}

fn jumps(body: &[S], l: &str) -> usize {
    let mut n = 0;
    each(body, &mut |s| n += matches!(s, S::Goto(g) if g == l) as usize);
    n
}

/// `x += c`, for a pointer in bytes.
fn step_statement(x: &str, c: i64, cx: &Cx) -> S {
    match cx.vars.get(x) {
        Some(t) if t.ptr > 0 => asg(id(x), cast(t.clone(), bin("+", cast(Ty::to("s8"), id(x)), num(c)))),
        _ => S::Expr(E::Asg("+=", Box::new(id(x)), Box::new(num(c)))),
    }
}

struct Rewrite<'a> {
    /// What each held before the first pass, where the loop leaves that alone.
    starts: &'a BTreeMap<String, Lin>,
    cx: &'a Cx,
    steps: &'a Steps,
    counter: &'a str,
    /// What steps at the end of a pass, in this order, and the locals written as one of these and a distance.
    kept: &'a [String],
    /// Set at the top of each pass, so never a step behind.
    tops: &'a BTreeSet<String>,
    family: &'a BTreeMap<String, (String, i64)>,
    /// The iteration index as a sum over the counter.
    k: Lin,
    /// The steps taken at each `goto`.
    at: std::cell::RefCell<BTreeMap<String, Steps>>,
}

impl Rewrite<'_> {
    /// `x` when `done` of its step is behind it, in the pass the counter names (`late`: the counter has stepped already).
    fn value(&self, x: &str, done: i64, late: bool) -> E {
        let s = self.steps[x];
        if let Some((r, d)) = self.family.get(x) {
            let c = d + done - if late && !self.tops.contains(r) { s } else { 0 };
            if c == 0 && r == x {
                return id(x);
            }
            let t = &self.cx.vars[x];
            if t.ptr == 0 && self.cx.vars[r].ptr == 0 {
                return Lin::atom(id(r)).add(&Lin { t: vec![], c }, 1).show();
            }
            let at = cast(Ty::to("s8"), id(r));
            return cast(t.clone(), if c == 0 { at } else { bin("+", at, num(c)) });
        }
        if x == self.counter {
            let l = Lin::atom(id(x)).add(&Lin { t: vec![], c: done - if late { s } else { 0 } }, 1);
            return l.show();
        }
        let l = self.k.clone().scale(s).add(&Lin { t: vec![], c: done - if late { s } else { 0 } }, 1);
        let t = &self.cx.vars[x];
        if t.ptr > 0 {
            if l == Lin::default() {
                return id(x);
            }
            // `i = n - 1; p = &r->t[i];`, both stepping down: `&r->t[i]` with no `n` in it
            if let Some(from) = self.starts.get(x).filter(|f| f.t.len() > 1) {
                let at = from.clone().add(&l, 1);
                if let Some(b) = at.t.iter().position(|t| t.1 == 1 && matches!(&t.0, E::Id(_) | E::Mem(..)) && self.cx.ty(&t.0).map_or(false, |t| t.ptr > 0 || !t.dims.is_empty())) {
                    let mut rest = at.clone();
                    let (base, _) = rest.t.remove(b);
                    if matches!(&rest.t[..], [(i, _)] if *i == id(self.counter)) {
                        return cast(t.clone(), bin("+", cast(Ty::to("s8"), base), rest.show()));
                    }
                }
            }
            cast(t.clone(), bin("+", cast(Ty::to("s8"), id(x)), l.show()))
        } else {
            l.add(&Lin::atom(id(x)), 1).show()
        }
    }
    fn expr(&self, e: E, st: &Steps, late: bool) -> E {
        match e {
            E::Id(ref n) if self.steps.contains_key(n) => self.value(n, *st.get(n).unwrap_or(&0), late),
            E::Asg(op, a, b) if matches!(*a, E::Id(_)) => E::Asg(op, a, Box::new(self.expr(*b, st, late))),
            e => map_kids(e, &mut |k| self.expr(k, st, late)),
        }
    }
    fn step(&self, out: &mut Vec<S>) {
        for x in self.kept {
            out.push(step_statement(x, self.steps[x], self.cx));
        }
    }
    fn list(&self, body: Vec<S>, st: &mut Steps, tail: bool) -> Vec<S> {
        let mut out = vec![];
        let n = body.len();
        for (at, s) in body.into_iter().enumerate() {
            if let Some((x, c)) = step_of(&s, self.cx) {
                if self.steps.contains_key(&x) {
                    *st.entry(x).or_insert(0) += c;
                    continue;
                }
            }
            let last = tail && at + 1 == n;
            let mut one = vec![s];
            if last {
                // the exit test: the counter has stepped
                if let S::If(c, a, b) = one.remove(0) {
                    let c = self.expr(c, st, true);
                    self.step(&mut out);
                    out.push(S::If(c, a, b));
                }
                continue;
            }
            match &mut one[0] {
                S::Goto(l) => {
                    self.at.borrow_mut().insert(l.clone(), st.clone());
                }
                S::Label(l) => {
                    if let Some(s) = self.at.borrow().get(l) {
                        *st = s.clone();
                    }
                }
                S::If(c, a, b) => {
                    let e = std::mem::replace(c, num(0));
                    *c = self.expr(e, st, false);
                    let (mut x, mut y) = (st.clone(), st.clone());
                    *a = self.list(std::mem::take(a), &mut x, false);
                    *b = self.list(std::mem::take(b), &mut y, false);
                    *st = if ends(a) { y } else { x };
                }
                S::Block(b) => *b = self.list(std::mem::take(b), st, false),
                S::Loop(_) | S::Do(..) | S::Switch(..) => map_body(&mut one, &mut |e| self.expr(e, st, false)),
                S::Continue => self.step(&mut out),
                _ => map_body(&mut one, &mut |e| self.expr(e, st, false)),
            }
            out.extend(one);
        }
        out
    }
}

/// The value `x` has before `body[at]`, when a statement above it in the same list sets it.
fn reaching(body: &[S], written: &[Names], at: usize, x: &str, cx: &Cx) -> Option<Lin> {
    for (s, w) in body[..at].iter().zip(written).rev() {
        if let S::Expr(E::Asg("=", a, b)) = s {
            if **a == id(x) {
                let l = cx.lin(b);
                return Some(l);
            }
        }
        if w.contains(x) || matches!(s, S::Label(_) | S::Case(_) | S::Default) {
            return None;
        }
    }
    None
}

impl Loops<'_> {
    pub fn fresh(&mut self, ty: &str) -> String {
        for n in ["i", "j", "k", "n", "m", "idx", "idx2", "idx3", "idx4", "idx5", "idx6"] {
            if !self.taken.contains(n) {
                self.taken.insert(n.into());
                self.cx.vars.insert(n.into(), Ty::of(ty));
                return n.into();
            }
        }
        String::new()
    }

    /// Rewrites every loop under `body`, outer ones first.
    pub fn all(&mut self, body: &mut Vec<S>) {
        let mut live = Live::default();
        let mut seen = usize::MAX;
        for n in 0..self.left {
            if seen != self.changed {
                // it holds for this very tree
                live = Live::of(body);
                seen = self.changed;
                self.jumped.clear();
                each(body, &mut |s| {
                    if let S::Goto(l) = s {
                        *self.jumped.entry(l.clone()).or_default() += 1;
                    }
                });
            }
            let mut at = n as i64;
            self.list(body, &BTreeMap::new(), &live, &mut at);
            if at >= 0 {
                break;
            }
        }
    }

    /// Rewrites the loop `at` loops further on. `above`: what is set before this list is entered.
    fn list(&mut self, body: &mut Vec<S>, above: &BTreeMap<String, Lin>, live: &Live, at: &mut i64) {
        let mut k = 0;
        // what each statement writes, worked out when a loop needs it
        let mut each_writes: Vec<Names> = vec![];
        while k < body.len() && *at >= 0 {
            let mut loops = false;
            each(std::slice::from_ref(&body[k]), &mut |s| loops |= matches!(s, S::Loop(_)));
            if !loops {
                k += 1;
                continue;
            }
            for s in &body[each_writes.len()..k] {
                each_writes.push(writes(std::slice::from_ref(s)).0);
            }
            let mut known = above.clone();
            // what holds before statement k
            let set: Names = each_writes.iter().flatten().cloned().collect();
            if body[..k].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default)) {
                known.retain(|x, _| set.contains(x));
            }
            for x in self.cx.vars.keys().filter(|x| set.contains(*x)) {
                match reaching(body, &each_writes, k, x, self.cx) {
                    Some(l) => {
                        known.insert(x.clone(), l);
                    }
                    None if body[..k].iter().zip(&each_writes).any(|(s, w)| w.contains(x) || matches!(s, S::Label(_) | S::Case(_) | S::Default)) => {
                        known.remove(x);
                    }
                    None => {}
                }
            }
            if matches!(body[k], S::Loop(_)) {
                *at -= 1;
                if *at < 0 {
                    if let Some(new) = self.one(&body[k], &known, live) {
                        self.changed += 1;
                        body.splice(k..=k, new);
                    }
                    return;
                }
            }
            let written = writes(std::slice::from_ref(&body[k])).0;
            let inner: BTreeMap<String, Lin> = if matches!(body[k], S::Loop(_) | S::Switch(..)) {
                known.into_iter().filter(|(x, l)| !written.contains(x) && !l.t.iter().any(|t| written.iter().any(|w| uses(&t.0, w)))).collect()
            } else {
                known
            };
            for b in bodies_mut(&mut body[k]) {
                self.list(b, &inner, live, at);
            }
            k += 1;
        }
    }

    /// `x = (i + 1) << 16;` at the end of a pass, with `x` set to `i << 16` before the loop: `x` is `i << 16` in each.
    fn next_values(&self, body: &mut Vec<S>, known: &BTreeMap<String, Lin>, after: Option<&Names>) {
        let mut k = 0;
        while k < body.len() {
            let found = (|| {
                let S::Expr(E::Asg("=", x, v)) = &body[k] else { return None };
                let E::Id(x) = &**x else { return None };
                if !self.cx.is_local(x) || self.keep.contains(x) || self.cx.vars[x].ptr > 0 || after.map_or(true, |a| a.contains(x)) || self.cx.loads(v) || step_of(&body[k], self.cx).is_some() {
                    return None;
                }
                let l = self.cx.lin(v);
                let [(E::Id(i), a)] = &l.t[..] else { return None };
                // the counter: one step at this level
                let steps: Vec<(usize, i64)> = body.iter().enumerate().filter_map(|(n, s)| step_of(s, self.cx).filter(|s| s.0 == *i).map(|s| (n, s.1))).collect();
                let [(at, by)] = steps[..] else { return None };
                let mut writers = [0, 0];
                each(body, &mut |s| {
                    let w = own(s).iter().any(|e| writes(&[S::Expr((*e).clone())]).0.contains(x));
                    let y = own(s).iter().any(|e| writes(&[S::Expr((*e).clone())]).0.contains(i));
                    writers[0] += w as usize;
                    writers[1] += y as usize;
                });
                let mut read_after = false;
                each_expr(&body[k + 1..], &mut |e| read_after |= *e == id(x));
                let mut skips = false;
                each(body, &mut |s| skips |= matches!(s, S::Continue | S::Label(_) | S::Goto(_)));
                if writers != [1, 1] || read_after || skips || self.keep.contains(i) {
                    return None;
                }
                // the value at the top of a pass, counted from the counter there
                let c = l.c + a * (if at < k { by } else { 0 } - by);
                let from = known.get(i)?.clone().scale(*a).add(&Lin { t: vec![], c }, 1);
                if known.get(x)?.clone().add(&from, -1).constant() != Some(0) {
                    return None;
                }
                Some((x.clone(), i.clone(), Lin { t: vec![(id(i), *a)], c }, at, by, *a))
            })();
            let Some((x, _, top, at, by, a)) = found else {
                k += 1;
                continue;
            };
            body.remove(k);
            let at = if at > k { at - 1 } else { at };
            for (n, s) in body[..k].iter_mut().enumerate() {
                let now = Lin { c: top.c - if n > at { a * by } else { 0 }, ..top.clone() }.show();
                let mut one = vec![std::mem::replace(s, S::Break)];
                map_body(&mut one, &mut |e| subst(e, &x, &now));
                *s = one.remove(0);
            }
        }
    }

    /// One loop over one counter: what to put before it, the loop, and what its variables hold after it.
    fn one(&mut self, s: &S, known: &BTreeMap<String, Lin>, live: &Live) -> Option<Vec<S>> {
        let S::Loop(body) = s else { return None };
        let mut body = body.clone();
        self.next_values(&mut body, known, live.after_loop(s).as_ref());
        let body = &body;
        let (written, _) = writes(body);
        let vars: BTreeSet<String> = written.iter().filter(|x| self.cx.is_local(x) && !self.keep.contains(*x)).cloned().collect();
        // a variable is out when anything but a step writes it
        let mut other = BTreeSet::new();
        each(body, &mut |s| {
            if step_of(s, self.cx).is_none() {
                for e in own(s) {
                    walk(e, &mut |e| {
                        if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) = e {
                            let mut a = &**a;
                            while let E::Cast(_, b) = a {
                                a = b;
                            }
                            if let E::Id(n) = a {
                                other.insert(n.clone());
                            }
                        }
                    });
                }
            }
        });
        let mut w = Walk { cx: self.cx, vars: vars.difference(&other).cloned().collect(), bad: BTreeSet::new(), out: Exits::default(), passed: BTreeSet::new(), label: false, jumped: &self.jumped };
        let end = w.list(body, Steps::new());
        // a label jumped to from outside
        let outside = w.passed.iter().any(|l| self.jumped.get(l).map_or(false, |n| *n > jumps(body, l)));
        if w.label || outside {
            return None;
        }
        let falls = end.is_some();
        w.out.cont.extend(end);
        let first = w.out.cont.first()?.clone();
        let mut steps = Steps::new();
        for (x, c) in first {
            if c != 0 && !w.bad.contains(&x) && w.vars.contains(&x) && w.out.cont.iter().all(|s| s.get(&x) == Some(&c)) {
                steps.insert(x, c);
            }
        }
        // every step of a kept induction must be seen by the walk (not one behind a jump)
        if steps.is_empty() {
            return None;
        }
        let out = std::mem::take(&mut w.out);
        // the last statement is the exit test, taken once every step is behind it
        let tail = falls
            && matches!(body.last(), Some(S::If(_, a, b)) if *a == [S::Break] && b.is_empty())
            && out.brk.iter().any(|b| steps.iter().all(|(x, c)| b.get(x) == Some(c)));
        let test: Option<&E> = match (body.first(), body.last()) {
            (_, Some(S::If(c, ..))) if tail => Some(c),
            (Some(S::If(c, a, b)), _) if *a == [S::Break] && b.is_empty() => Some(c),
            _ => None,
        };
        // the counter: an integer that steps by one from a known start, the one the test reads first
        // (`i = n - 1; p = &t[i];`: where `p` starts, said with what the loop leaves alone)
        let fixed_start = |x: &str| {
            known.get(x).map(|l| {
                l.t.iter().fold(Lin { t: vec![], c: l.c }, |acc, (a, k)| match a {
                    E::Id(n) if n != x && written.contains(n) && known.contains_key(n) => acc.add(&known[n], *k),
                    a => acc.add(&Lin::atom(a.clone()), *k),
                })
            })
        };
        let start = |x: &str| fixed_start(x).filter(|l| l.t.iter().all(|t| !written.iter().any(|w| uses(&t.0, w)) && !self.cx.loads(&t.0)));
        let mut family: BTreeMap<String, (String, i64)> = BTreeMap::new();
        let mut kept: Vec<String> = vec![];
        if self.cursors {
            let walks: Vec<String> = steps
                .iter()
                .filter(|(x, c)| self.cx.vars[*x].ptr > 0 || c.abs() >= 4 && known.get(*x).map_or(true, |l| l.constant().is_none()))
                .map(|x| x.0.clone())
                .collect();
            let apart = |x: &str, y: &str| {
                let (a, b) = (known.get(x).cloned().unwrap_or(Lin::atom(id(x))), known.get(y).cloned().unwrap_or(Lin::atom(id(y))));
                let from = |a: &Lin, b: &Lin| a.clone().add(b, -1).constant();
                from(&a, &b).or_else(|| from(&a, &Lin::atom(id(y)))).or_else(|| from(&Lin::atom(id(x)), &b))
            };
            let mut groups: Vec<Vec<(String, i64)>> = vec![];
            for x in walks {
                match groups.iter_mut().find_map(|g| if steps[&g[0].0] == steps[&x] { apart(&x, &g[0].0).map(|d| (g, d)) } else { None }) {
                    Some((g, d)) => g.push((x, d)),
                    None => groups.push(vec![(x, 0)]),
                }
            }
            for g in groups {
                // `p--;` first and then its reads: that is how it was written
                if let [(x, _)] = &g[..] {
                    let at = body.iter().position(|s| {
                        let mut y = false;
                        each_expr(std::slice::from_ref(s), &mut |e| y |= *e == id(x));
                        y
                    });
                    if at.map_or(false, |k| step_of(&body[k], self.cx).map_or(false, |s| s.0 == *x)) && !test.map_or(false, |t| uses(t, x)) {
                        steps.remove(x);
                        continue;
                    }
                }
                let main = g.iter().find(|x| test.map_or(false, |t| uses(t, &x.0))).or(g.iter().min_by_key(|x| x.1)).unwrap().clone();
                for (x, d) in g {
                    family.insert(x, (main.0.clone(), d - main.1));
                }
                kept.push(main.0);
            }
            // the one the test reads steps last
            kept.sort_by_key(|x| test.map_or(false, |t| uses(t, x)));
        }
        let mut pick: Vec<(i32, String)> = vec![];
        for (x, c) in &steps {
            if family.contains_key(x) || self.cx.vars[x].ptr > 0 || c.abs() != 1 || start(x).is_none() {
                continue;
            }
            let in_test = test.map_or(false, |t| uses(t, x));
            let plain = matches!(self.cx.unit.plain(&self.cx.vars[x]).base.as_str(), "s32" | "u32");
            pick.push((if in_test { 0 } else { 4 } + if *c < 0 { 2 } else { 0 } + !plain as i32, x.clone()));
        }
        pick.sort();
        // `t[n] = v; j -= 1; n += 1;` until `j` is -1, with `n` read after the loop: nothing here is said with a counter
        let after = live.after_loop(s);
        let counts = |x: &String| steps[x] == 1 && start(x).is_none() && self.cx.vars[x].ptr == 0 && after.as_ref().map_or(false, |a| a.contains(x));
        let down = |x: &String| steps[x] == -1 && test.map_or(false, |t| uses(t, x));
        if !self.cursors && steps.len() == 2 && steps.keys().any(counts) && steps.keys().any(down) {
            return None;
        }
        let mut before = vec![];
        let starts: BTreeMap<String, Lin> = steps.keys().filter_map(|x| Some((x.clone(), start(x)?))).collect();
        let up = steps.values().filter(|c| **c > 0).count();
        let down_only = |x: &str| steps[x] < 0 && up > 0;
        let (counter, k) = match pick.first() {
            Some((_, x)) if !down_only(x) => {
                let s = steps[x];
                (x.clone(), Lin::atom(id(x)).add(&start(x)?, -1).scale(s))
            }
            _ if self.cursors => {
                steps.retain(|x, _| family.contains_key(x));
                if steps.is_empty() {
                    return None;
                }
                (String::new(), Lin::default())
            }
            _ => {
                // no counter: one of our own, when the test compares an induction with something fixed
                let t = test?;
                let fixed = match t {
                    E::Bin("<" | ">" | "<=" | ">=" | "==" | "!=", a, b) => {
                        let l = self.cx.lin(a).add(&self.cx.lin(b), -1);
                        // (`p = q; .. while (p < q + 0x54)`: what `q` was loaded from doesn't matter)
                        let from = |all: bool| {
                            l.t.iter().fold(Lin { t: vec![], c: l.c }, |acc, (a, k)| match a {
                                E::Id(n) => match known.get(n).filter(|_| all || steps.contains_key(n)) {
                                    Some(v) => acc.add(v, *k),
                                    None => acc.add(&Lin::atom(a.clone()), *k),
                                },
                                a => acc.add(&Lin::atom(a.clone()), *k),
                            })
                        };
                        from(true).constant().is_some() || from(false).constant().is_some()
                    }
                    _ => false,
                };
                if !fixed && steps.len() < 2 {
                    return None;
                }
                let n = self.fresh("s32");
                if n.is_empty() {
                    return None;
                }
                before.push(asg(id(&n), num(0)));
                steps.insert(n.clone(), 1);
                (n.clone(), Lin::atom(id(&n)))
            }
        };
        if !counter.is_empty() {
            kept.push(counter.clone());
        }
        // what the variables hold after the loop: only when every way out agrees with the counter
        let after = live.after_loop(s);
        let mut later = vec![];
        let mut apart = vec![];
        'steps: for x in steps.keys() {
            let after = after.as_ref()?;
            let gone = out.gone.iter().any(|(l, _)| live.at_label(l).map_or(false, |n| n.contains(x)));
            if gone {
                return None;
            }
            if !after.contains(x) {
                continue;
            }
            let own = steps[x];
            let n = out.brk.len();
            for (at, b) in out.brk.iter().enumerate() {
                let done = b.get(x).copied().unwrap_or(0);
                let want = if tail && at + 1 == n { own } else { 0 };
                if done != want {
                    // (`n++` in every pass that wrote something: a count of its own, read after the loop)
                    if kept.contains(x) || family.contains_key(x) {
                        return None;
                    }
                    apart.push(x.clone());
                    continue 'steps;
                }
            }
            if !kept.contains(x) {
                later.push(x.clone());
            }
        }
        steps.retain(|x, _| !apart.contains(x));
        // p = &t[i] at the top of the pass
        let mut tops = Names::new();
        let mut top: Vec<S> = vec![];
        if self.elements && !counter.is_empty() {
            for r in kept.clone() {
                let own = family.iter().filter(|f| f.1 .0 == r).any(|f| live.after_loop(s).map_or(true, |a| a.contains(f.0)));
                if r == counter || own || self.cx.vars[&r].ptr == 0 || matches!(body.first(), Some(S::If(c, ..)) if uses(c, &r)) {
                    continue;
                }
                let Some(from) = starts.get(&r).cloned() else { continue };
                let at = from.add(&k, steps[&r]);
                let mut rest = at.clone();
                let sum = match at.t.iter().position(|t| t.1 == 1 && matches!(t.0, E::Un("&", _))) {
                    Some(n) => bin("+", cast(Ty::to("s8"), rest.t.remove(n).0), rest.show()),
                    None => at.show(),
                };
                top.push(asg(id(&r), cast(self.cx.vars[&r].clone(), sum)));
                kept.retain(|x| *x != r);
                self.made.insert(r.clone());
                tops.insert(r);
            }
        }
        let r = Rewrite { starts: &starts, tops: &tops, cx: self.cx, steps: &steps, counter: &counter, kept: &kept, family: &family, k, at: Default::default() };
        let mut st = Steps::new();
        let mut new = r.list(body.clone(), &mut st, tail);
        if falls && !tail {
            r.step(&mut new);
        }
        let mut after: Vec<S> = vec![];
        for x in later {
            let v = r.value(&x, 0, false);
            after.push(asg(id(&x), v));
        }
        let head = matches!(new.first(), Some(S::If(_, a, b)) if *a == [S::Break] && b.is_empty()) as usize;
        new.splice(head..head, top);
        before.push(S::Loop(new));
        before.extend(after);
        Some(before)
    }
}

impl Live {
    fn after_loop(&self, s: &S) -> Option<Names> {
        self.loops.get(&(s as *const S as usize)).cloned()
    }
    fn at_label(&self, l: &str) -> Option<&Names> {
        self.labels.get(l)
    }
}

// --- conditions ---

fn unsigned(e: &E, cx: &Cx) -> bool {
    cx.promoted(e).map_or(false, |t| t.ptr > 0 || t.base == "u32")
}

/// The comparison with its sides the other way round.
fn turned(op: &'static str) -> &'static str {
    match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        o => o,
    }
}

/// A comparison of the counter with a constant, solved: `(s32) (p + i * 8) < (s32) (p + 0x20)` is `i < 4`.
pub fn solve(e: &E, counter: &str, cx: &Cx) -> E {
    match e {
        E::Bin(op @ ("&&" | "||"), a, b) => bin(op, solve(a, counter, cx), solve(b, counter, cx)),
        E::Bin(op @ ("<" | ">" | "<=" | ">=" | "==" | "!="), a, b) => {
            if cx.ty(a).map_or(true, |t| t.is_float()) || cx.ty(b).map_or(true, |t| t.is_float()) {
                return e.clone();
            }
            let l = cx.lin(a).add(&cx.lin(b), -1);
            let (k, c) = (l.coef(counter), l.c);
            // `n - 1 > i - 1` is `i < n`
            if let (true, 1 | -1, 0, [x, y]) = (l.t.len() == 2, k, c, &l.t[..]) {
                let ((n, m), word) = (if x.0 == id(counter) { y } else { x }, |e: &E| cx.promoted(e).map_or(false, |t| t.ptr == 0 && t.base == "s32"));
                let moved = cx.lin(a).c != 0 && cx.lin(b).c != 0;
                if *m == -k && moved && word(a) && word(b) && word(n) && word(&id(counter)) {
                    let op = if k > 0 { *op } else { turned(op) };
                    return bin(op, id(counter), n.clone());
                }
            }
            if l.t.len() != 1 || k == 0 {
                return e.clone();
            }
            if matches!((&**a, &**b), (E::Id(_), E::Num(..))) {
                return e.clone();
            }
            // k * i + c op 0
            let (op, k, c) = if k < 0 { (turned(op), -k, -c) } else { (*op, k, c) };
            let up = |n: i64| n.div_euclid(k) + (n.rem_euclid(k) != 0) as i64;
            let (op, n) = match op {
                "<" => ("<", up(-c)),
                ">=" => (">=", up(-c)),
                "<=" => ("<=", (-c).div_euclid(k)),
                ">" => (">", (-c).div_euclid(k)),
                o if c % k == 0 => (o, -c / k),
                _ => return e.clone(),
            };
            // addresses compare unsigned, and so does the counter they were made from
            let u = !matches!(op, "==" | "!=") && (unsigned(a, cx) || unsigned(b, cx)) && n > 0 && !cx.vars.get(counter).map_or(false, |t| t.base == "u32" || t.ptr > 0);
            bin(op, id(counter), if u { E::Num(n, format!("{}U", show(&num(n)))) } else { num(n) })
        }
        e => e.clone(),
    }
}

/// A form two spellings of one test share.
pub fn canon(e: &E, cx: &Cx) -> String {
    let side = |e: &E| {
        let l = cx.lin(e);
        let mut t: Vec<String> = l.t.iter().map(|(a, k)| format!("{k}*{}", plain(a, cx))).collect();
        t.sort();
        format!("{}+{}", t.join("+"), l.c)
    };
    match e {
        E::Un("!", a) if !matches!(**a, E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||", ..)) => format!("{} == 0", side(a)),
        E::Un("!", a) => canon(&opposite(a), cx),
        E::Bin(op @ ("&&" | "||"), a, b) => format!("({} {op} {})", canon(a, cx), canon(b, cx)),
        E::Bin(op @ ("<" | ">" | "<=" | ">=" | "==" | "!="), a, b) => {
            let u = unsigned(a, cx) || unsigned(b, cx);
            let (x, y) = (cx.lin(a), cx.lin(b));
            // 0 < n and n >= 1 and, unsigned, n != 0 are one test
            let (op, a, b, x, y) = match *op {
                ">" => ("<", b, a, y, x),
                ">=" => ("<=", b, a, y, x),
                o => (o, a, b, x, y),
            };
            // an unsigned byte or halfword is never below zero, however it is compared
            let whole = |e: &E| {
                let mut e = e;
                while let E::Cast(t, a) = e {
                    if t.ptr > 0 || !matches!(t.base.as_str(), "s32" | "u32" | "int") {
                        break;
                    }
                    e = a;
                }
                cx.ty(e).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(cx.unit.plain(&t).base.as_str(), "u8" | "u16"))
            };
            let u = u || op == "<" && whole(b) || op == "<=" && x.constant() == Some(1) && whole(b);
            if u && op == "<" && x.constant() == Some(0) {
                return format!("{} != 0", side(b));
            }
            if u && op == "<=" && y.constant() == Some(0) {
                return format!("{} == 0", side(a));
            }
            if op == "<=" && x.constant() == Some(1) {
                return if u { format!("{} != 0", side(b)) } else { format!("0 < {}", side(b)) };
            }
            if op == "<" && x.constant() == Some(0) {
                return format!("0 < {}", side(b));
            }
            if matches!(op, "==" | "!=") {
                let (p, q) = (side(a), side(b));
                let zero = |s: &String| s == "+0";
                if zero(&q) {
                    return format!("{p} {op} 0");
                }
                if zero(&p) {
                    return format!("{q} {op} 0");
                }
                return if p < q { format!("{p} {op} {q}") } else { format!("{q} {op} {p}") };
            }
            format!("{} {op} {}{}", side(a), side(b), if u { " u" } else { "" })
        }
        e => format!("{} != 0", side(e)),
    }
}

/// An expression with its reads written one way.
fn plain(e: &E, cx: &Cx) -> String {
    fn go(e: E, cx: &Cx) -> E {
        let named = |e: &E| matches!(e, E::Un("&", a) if matches!(**a, E::Id(_)));
        if named(&e) {
            return e;
        }
        // a scalar symbol is read as the first row of a table over it is
        let scalar = matches!(&e, E::Id(n) if !cx.is_local(n)) && cx.ty(&e).map_or(false, |t| t.dims.is_empty() && t.func.is_none());
        if scalar || matches!(e, E::Un("*", _) | E::Index(..) | E::Mem(..)) {
            if let Some((l, t)) = cx.address(&e) {
                let mut l = Lin { t: l.t.into_iter().map(|(a, k)| (if named(&a) { a } else { map_kids(a, &mut |x| go(x, cx)) }, k)).collect(), c: l.c };
                l.t.sort_by_key(|(a, _)| show(a));
                return un("*", cast(t.pointer_to_row(), l.show()));
            }
        }
        map_kids(e, &mut |k| go(k, cx))
    }
    show(&go(e.clone(), cx))
}

/// The value of a comparison between constants.
pub fn decide(e: &E, cx: &Cx) -> Option<bool> {
    match e {
        E::Bin("&&", a, b) => Some(decide(a, cx)? && decide(b, cx)?),
        E::Bin("||", a, b) => Some(decide(a, cx)? || decide(b, cx)?),
        E::Bin(op, a, b) => {
            let (a, b) = (cx.lin(a).constant()?, cx.lin(b).constant()?);
            Some(match *op {
                "<" => a < b,
                ">" => a > b,
                "<=" => a <= b,
                ">=" => a >= b,
                "==" => a == b,
                "!=" => a != b,
                _ => return None,
            })
        }
        _ => None,
    }
}

/// A step as `Rewrite::step` writes it.
fn step_text(s: &S, cx: &Cx) -> Option<(String, i64)> {
    match s {
        S::Expr(E::Asg("+=", a, b)) => match (&**a, &**b) {
            (E::Id(n), E::Num(v, _)) => Some((n.clone(), *v)),
            _ => None,
        },
        S::Expr(E::Asg("=", _, _)) => step_of(s, cx).filter(|x| cx.vars[&x.0].ptr > 0 && *s == step_statement(&x.0, x.1, cx)),
        _ => None,
    }
}

/// Writes each `Loop` as the loop a person would: `for` with a counter, else `while`, `do`, `while (1)`.
/// `guard`: the test known to hold where this list starts.
pub fn write_loops(body: Vec<S>, cx: &Cx, guard: Option<&str>) -> Vec<S> {
    let mut out: Vec<S> = vec![];
    for s in body {
        match s {
            S::Loop(mut b) => {
                // while (1) { if (c) return 0; ... } with no other way on: the return follows the loop
                let mut past = vec![];
                if !has_break(&b) {
                    let n = b.len();
                    for k in [0, n.saturating_sub(1)] {
                        if let Some(S::If(_, a, e)) = b.get_mut(k) {
                            if e.is_empty() && matches!(a[..], [S::Return(_)] | [_, S::Return(_)] | [_, _, S::Return(_)]) {
                                past = std::mem::replace(a, vec![S::Break]);
                                break;
                            }
                        }
                    }
                }
                // `if (n == 0) { return v; }` just above: the loop starts with the test known as well
                let left = out.iter().rev().find(|s| !matches!(s, S::Expr(E::Asg("=", x, v)) if matches!(**x, E::Id(_)) && pure(v)));
                let left = match left {
                    Some(S::If(c, a, e)) if e.is_empty() && matches!(a.last(), Some(S::Return(_))) => Some(canon(&not(c), cx)),
                    _ => None,
                };
                let made = one_loop(b, cx, left.as_deref().or(guard), &mut out);
                out.push(made);
                out.extend(past);
            }
            S::If(c, mut a, b) => {
                let g = canon(&c, cx);
                // i = 0; if (0 < n) { do ... }: the start belongs to the loop, when the loop then takes the test
                // (a search has the test of what it found below it)
                let at = a.iter().position(|s| matches!(s, S::Loop(_))).filter(|at| at + 1 == a.len() || matches!(a.last(), Some(S::If(..))));
                if let (true, Some(S::Loop(inner))) = (b.is_empty(), at.map(|at| &a[at])) {
                    if let Some((x, _)) = inner.iter().rev().take(2).find_map(|s| step_text(s, cx)) {
                        if let Some((k, v)) = start_above(&x, &out, cx) {
                            if !uses(&c, &x) && !a.iter().any(|s| matches!(s, S::Expr(E::Asg("=", y, _)) if **y == id(&x))) {
                                a.insert(0, asg(id(&x), v));
                                let mut made = write_loops(vec![S::If(c.clone(), a.clone(), vec![])], cx, None);
                                found_below(&mut made, cx);
                                if matches!(&made[..], [S::If(..)]) && !matches!(a.last(), Some(S::Loop(_))) {
                                    let mut short = a.clone();
                                    if read_in_search(&mut short) {
                                        made = write_loops(vec![S::If(c.clone(), short, vec![])], cx, None);
                                        found_below(&mut made, cx);
                                    }
                                }
                                if !matches!(&made[..], [S::If(..)]) {
                                    out.remove(k);
                                    out.extend(made);
                                    continue;
                                }
                                a.remove(0);
                            }
                        }
                    }
                }
                let a = write_loops(a, cx, Some(&g));
                let b = write_loops(b, cx, Some(&canon(&not(&c), cx)));
                if b.is_empty() && first_test(&a, &g, cx) {
                    out.extend(a);
                    continue;
                }
                out.push(S::If(c, a, b));
            }
            S::Switch(e, b) => out.push(S::Switch(e, write_loops(b, cx, None))),
            S::Block(b) => out.push(S::Block(write_loops(b, cx, None))),
            S::Do(b, c) => out.push(S::Do(write_loops(b, cx, None), c)),
            S::While(c, b) => out.push(S::While(c, write_loops(b, cx, None))),
            s => out.push(s),
        }
    }
    out
}

/// `if (0 < n) { for (i = 0; i < n; i++) ... }`: whether the loop that ends `a` tests `g` itself, with nothing before it
/// that may not run without the test (a float global can be read either way).
pub fn first_test(a: &[S], g: &str, cx: &Cx) -> bool {
    let Some(S::For(Some(E::Asg(_, x, v)), Some(t), _, _)) = a.last() else { return false };
    let E::Id(n) = &**x else { return false };
    a[..a.len() - 1].iter().all(|s| matches!(s, S::Expr(E::Asg("=", x, v)) if matches!(**x, E::Id(_)) && pure(v) && (matches!(**v, E::Id(_)) && cx.ty(v).map_or(false, |t| t.is_float()) || !cx.loads(v))))
        && canon(&known_tests(subst(t.clone(), n, v), cx), cx) == g
}

/// The guards of loops once more: what stood between a test and its loop (`p = gTable;`) is now read where it is used.
pub fn guards_in_loops(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            guards_in_loops(b, cx);
        }
        if matches!(&body[k], S::If(c, a, b) if b.is_empty() && first_test(a, &canon(c, cx), cx)) {
            let S::If(_, a, _) = body.remove(k) else { unreachable!() };
            let n = a.len();
            body.splice(k..k, a);
            k += n - 1;
        }
        // if (n == 0) { return v; } for (i = 0; i < n; i++) { .. } return v;
        let same = |b: &[S], v: &S| matches!(b, [r @ S::Return(_)] if r == v);
        if matches!(&body[k], S::If(_, a, b) if b.is_empty() && a.len() == 1 && matches!(a[0], S::Return(_))) {
            let to = (k + 1..body.len()).find(|&j| !matches!(body[j], S::Expr(E::Asg("=", ..)))).unwrap_or(k);
            let S::If(c, a, _) = &body[k] else { unreachable!() };
            if to > k && body.get(to + 1).map_or(false, |v| same(a, v)) && first_test(&body[k + 1..=to], &canon(&not(c), cx), cx) {
                body.remove(k);
                continue;
            }
        }
        k += 1;
    }
}

/// A pointer's `!= end`, now the counter's own `i != 4`: `i < 4` when it counts up to there by one.
fn below(old: &E, new: E, step: i64, from: Option<&E>, cx: &Cx) -> E {
    match (&new, from.and_then(|v| cx.lin(v).constant())) {
        (E::Bin("!=", i, n), Some(v)) if new != *old && step == 1 && matches!(**n, E::Num(m, _) if v < m) => bin("<", (**i).clone(), (**n).clone()),
        _ => new,
    }
}

/// `ok & (0 < 8)` is `ok & 1`.
fn known_tests(e: E, cx: &Cx) -> E {
    match e {
        E::Bin("&", a, b) => {
            let one = |e: E| match decide(&e, cx) {
                Some(y) if matches!(e, E::Bin("<" | ">" | "<=" | ">=" | "==" | "!=", ..)) => num(y as i64),
                _ => e,
            };
            bin("&", one(*a), one(*b))
        }
        e => e,
    }
}

/// Where a counter starts: the statement of `above` that sets it, with nothing after that reads it or changes the value.
fn start_above(x: &str, above: &[S], cx: &Cx) -> Option<(usize, E)> {
    for (k, s) in above.iter().enumerate().rev() {
        if let S::Expr(E::Asg("=", a, v)) = s {
            if **a == id(x) {
                let safe = above[k + 1..].iter().all(|s| {
                    let mut y = !matches!(s, S::Label(_) | S::Case(_) | S::Default);
                    let w = writes(std::slice::from_ref(s));
                    each_expr(std::slice::from_ref(s), &mut |e| y &= *e != id(x));
                    walk(v, &mut |e| y &= !matches!(e, E::Id(n) if w.0.contains(n)));
                    y
                }) && (!cx.loads(v) || k + 1 == above.len());
                return safe.then(|| (k, (**v).clone()));
            }
        }
        if writes(std::slice::from_ref(s)).0.contains(x) {
            return None;
        }
    }
    None
}

fn one_loop(b: Vec<S>, cx: &Cx, guard: Option<&str>, above: &mut Vec<S>) -> S {
    let exit = |s: Option<&S>| match s {
        Some(S::If(c, a, b)) if *a == [S::Break] && b.is_empty() => Some(not(c)),
        _ => None,
    };
    let plus = |x: &str, c: i64| if let (Some(_), S::Expr(e)) = (cx.vars.get(x).filter(|t| t.ptr > 0), step_statement(x, c, cx)) { e } else if c == 1 { E::Post("++", Box::new(id(x))) } else if c == -1 { E::Post("--", Box::new(id(x))) } else { E::Asg("+=", Box::new(id(x)), Box::new(num(c))) };
    let start = |x: &str, above: &Vec<S>| start_above(x, above, cx);
    let n = b.len();
    // head-tested
    let tail_step = n >= 3 && exit(b.last()).is_some() && step_text(&b[n - 2], cx).is_some();
    // while (1) { if (i >= n) break; ...; i++; if (failed) break; } with failed clear at the start: the loop tests both
    if let (Some(t), Some(f), true) = (exit(b.first()), exit(b.last()), tail_step) {
        let flag = match &f {
            E::Bin("==" | "!=", a, k) if matches!(**k, E::Num(..)) => Some(&**a),
            E::Un("!", a) => Some(&**a),
            a => Some(a),
        };
        if let (Some((x, c)), Some(E::Id(flag))) = (step_text(&b[n - 2], cx), flag) {
            let clear = start(flag, above).map_or(false, |(_, v)| decide(&subst(f.clone(), flag, &v), cx) == Some(true)) || guard.map_or(false, |g| g == canon(&f, cx));
            let mut rest = b[1..n - 2].to_vec();
            if clear && cx.is_local(flag) && uses(&t, &x) && steps_before_continue(&mut rest, &b[n - 2]) {
                let init = start(&x, above).map(|(k, v)| {
                    above.remove(k);
                    v
                });
                let test = bin("&&", f.clone(), solve(&t, &x, cx));
                return S::For(init.map(|v| E::Asg("=", Box::new(id(&x)), Box::new(v))), Some(test), Some(plus(&x, c)), write_loops(rest, cx, None));
            }
        }
    }
    if let (Some(t), false) = (exit(b.first()), tail_step) {
        let mut rest = b[1..].to_vec();
        if let Some((x, c)) = rest.last().and_then(|s| step_text(s, cx)) {
            let step = rest.pop().unwrap();
            if steps_before_continue(&mut rest, &step) {
                let from = start(&x, above);
                let t = below(&t, solve(&t, &x, cx), c, from.as_ref().map(|f| &f.1), cx);
                let init = from.map(|(k, v)| {
                    above.remove(k);
                    v
                });
                let rest = write_loops(rest, cx, Some(&canon(&t, cx)));
                return S::For(init.map(|v| E::Asg("=", Box::new(id(&x)), Box::new(v))), Some(t), Some(plus(&x, c)), rest);
            }
            rest.push(step);
        }
        return S::While(t, write_loops(rest, cx, None));
    }
    if let Some(t) = exit(b.last()) {
        if n >= 2 {
            if let Some((x, c)) = step_text(&b[n - 2], cx) {
                let mut rest = b[..n - 2].to_vec();
                let from = start(&x, above);
                let t = below(&t, solve(&t, &x, cx), c, from.as_ref().map(|f| &f.1), cx);
                let first = from.as_ref().map(|(_, v)| known_tests(subst(t.clone(), &x, v), cx));
                let sure = first.map_or(false, |f| decide(&f, cx) == Some(true) || guard.map_or(false, |g| g == canon(&f, cx)));
                if sure && steps_before_continue(&mut rest, &b[n - 2]) {
                    let init = from.map(|(k, v)| {
                        above.remove(k);
                        v
                    });
                    let rest = write_loops(rest, cx, None);
                    return S::For(init.map(|v| E::Asg("=", Box::new(id(&x)), Box::new(v))), Some(t), Some(plus(&x, c)), rest);
                }
                if !has_continue(&b[..n - 2]) {
                    let mut rest = write_loops(b[..n - 2].to_vec(), cx, None);
                    rest.push(S::Expr(plus(&x, c)));
                    return S::Do(rest, t);
                }
            }
        }
        if !has_continue(&b[..n - 1]) {
            return S::Do(write_loops(b[..n - 1].to_vec(), cx, None), t);
        }
    }
    S::Loop(write_loops(b, cx, None))
}

fn has_break(b: &[S]) -> bool {
    b.iter().any(|s| match s {
        S::Break => true,
        S::If(_, a, b) => has_break(a) || has_break(b),
        S::Block(b) => has_break(b),
        _ => false,
    })
}

pub fn has_continue(b: &[S]) -> bool {
    b.iter().any(|s| match s {
        S::Continue => true,
        S::If(_, a, b) => has_continue(a) || has_continue(b),
        S::Block(b) | S::Switch(_, b) => has_continue(b),
        _ => false,
    })
}

/// Takes `step` away before each `continue`; false (and nothing changed) when one has none.
fn steps_before_continue(b: &mut Vec<S>, step: &S) -> bool {
    fn go(b: &mut Vec<S>, step: &S) -> bool {
        let mut k = 0;
        while k < b.len() {
            match &mut b[k] {
                S::Continue => {
                    if k == 0 || b[k - 1] != *step {
                        return false;
                    }
                    b.remove(k - 1);
                    k -= 1;
                }
                S::If(_, x, y) => {
                    if !go(x, step) || !go(y, step) {
                        return false;
                    }
                }
                S::Block(x) | S::Switch(_, x) => {
                    if !go(x, step) {
                        return false;
                    }
                }
                _ => {}
            }
            k += 1;
        }
        true
    }
    let mut new = b.clone();
    let good = go(&mut new, step);
    if good {
        *b = new;
    }
    good
}

/// The first value past a `for` counter's range: `i` and 5 for `for (i = 0; i < 5; i++)`.
pub fn range(s: &S, cx: &Cx) -> Option<(String, i64)> {
    let S::For(Some(E::Asg("=", x, from)), Some(E::Bin(op, a, b)), ..) = s else { return None };
    let (from, n) = (cx.lin(from).constant()?, cx.lin(b).constant()?);
    let E::Id(x) = &**x else { return None };
    if **a != id(x) {
        return None;
    }
    Some((
        x.clone(),
        match *op {
            "<" | "!=" if n > from => n,
            "<=" => n + 1,
            ">=" | ">" => from + 1,
            _ => return None,
        },
    ))
}
