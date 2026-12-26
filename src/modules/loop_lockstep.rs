//! What holds at each statement of a `c_tree` body, followed through its arms, loops and jumps, and three rewrites
//! that need it. For `typed_record_loops`.
//!
//! * [`lockstep`]: a cursor m2c steps in several arms beside a count, `*p = 6; p++; n++;`, is `t[n]`.
//! * [`on_the_count`]: a pointer that is wherever a count says, set again with it too, is `t[i][n]`.
//! * [`latches`]: a flag every path sets to the loop's own test, `more = n < end; .. } while (more != 0);`, is that test.
use super::c_tree::*;
use super::loop_inductions::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::record_layout::{navigate, Use};
use std::collections::BTreeMap;

/// Follows `T` through a body. `at` sees every statement (its own expressions, not its arms) with what holds before it,
/// and makes it what holds after; `last` is false while a loop's head isn't settled yet.
struct Flow<'a, T> {
    at: &'a mut dyn FnMut(&mut S, &mut T, bool),
    meet: fn(&T, &T) -> T,
    gone: Vec<(String, T)>,
    brk: Vec<T>,
    cont: Vec<T>,
    passed: Names,
    last: bool,
    failed: bool,
}

impl<T: Clone + PartialEq> Flow<'_, T> {
    fn join(&self, all: impl IntoIterator<Item = T>) -> Option<T> {
        all.into_iter().reduce(|a, b| (self.meet)(&a, &b))
    }
    fn list(&mut self, b: &mut [S], mut now: Option<T>) -> Option<T> {
        for s in b {
            now = self.one(s, now);
        }
        now
    }
    fn one(&mut self, s: &mut S, now: Option<T>) -> Option<T> {
        if let S::Label(l) = s {
            self.passed.insert(l.clone());
            let (here, on): (Vec<_>, Vec<_>) = std::mem::take(&mut self.gone).into_iter().partition(|g| g.0 == *l);
            self.gone = on;
            return self.join(here.into_iter().map(|g| g.1).chain(now));
        }
        // (no control: only a label inside brings some)
        let after = now.map(|mut t| {
            (self.at)(s, &mut t, self.last);
            t
        });
        match s {
            S::Break => {
                self.brk.extend(after);
                None
            }
            S::Continue => {
                self.cont.extend(after);
                None
            }
            S::Return(_) => None,
            S::Goto(l) => {
                self.failed |= self.passed.contains(l);
                self.gone.extend(after.map(|t| (l.clone(), t)));
                None
            }
            S::If(_, a, b) => {
                let x = self.list(a, after.clone());
                let y = self.list(b, after);
                self.join(x.into_iter().chain(y))
            }
            S::Block(b) => self.list(b, after),
            S::Loop(b) => {
                let (brk, cont) = (std::mem::take(&mut self.brk), std::mem::take(&mut self.cont));
                let (gone, passed, last) = (self.gone.clone(), self.passed.clone(), self.last);
                let mut head = after;
                self.last = false;
                for n in 0.. {
                    let end = self.list(b, head.clone());
                    let back: Vec<T> = std::mem::take(&mut self.cont).into_iter().chain(end).collect();
                    let new = self.join(head.clone().into_iter().chain(back));
                    if self.last {
                        break;
                    }
                    if new == head {
                        self.last = last;
                        if !last {
                            break;
                        }
                    }
                    self.failed |= n > 8;
                    if self.failed {
                        break;
                    }
                    head = new;
                    self.brk.clear();
                    (self.gone, self.passed) = (gone.clone(), passed.clone());
                }
                self.last = last;
                let out = std::mem::replace(&mut self.brk, brk);
                self.cont = cont;
                self.join(out)
            }
            S::Switch(_, b) => {
                let brk = std::mem::take(&mut self.brk);
                let mut now: Option<T> = None;
                let mut whole = false;
                for s in b {
                    if matches!(s, S::Case(_) | S::Default) {
                        whole |= matches!(s, S::Default);
                        now = self.join(now.into_iter().chain(after.clone()));
                    }
                    now = self.one(s, now);
                }
                let out = std::mem::replace(&mut self.brk, brk);
                self.join(out.into_iter().chain(now).chain(after.filter(|_| !whole)))
            }
            S::While(..) | S::Do(..) | S::For(..) => {
                self.failed = true;
                None
            }
            _ => after,
        }
    }
}

/// Runs `at` over a body from `from`; whether it could: no jump back, no loop of another kind.
pub fn follow<T: Clone + PartialEq>(b: &mut [S], from: T, meet: fn(&T, &T) -> T, at: &mut dyn FnMut(&mut S, &mut T, bool)) -> bool {
    let mut f = Flow { at, meet, gone: vec![], brk: vec![], cont: vec![], passed: Names::new(), last: true, failed: false };
    f.list(b, Some(from));
    !f.failed
}

fn count(b: &[S], n: &str) -> usize {
    let mut k = 0;
    each_expr(b, &mut |e| k += matches!(e, E::Id(x) if x == n) as usize);
    k
}

/// How often the function names each local and jumps to each label.
struct Whole {
    names: BTreeMap<String, usize>,
    jumps: BTreeMap<String, usize>,
}

fn jumps(b: &[S]) -> BTreeMap<String, usize> {
    let mut out: BTreeMap<String, usize> = BTreeMap::new();
    each(b, &mut |s| {
        if let S::Goto(l) = s {
            *out.entry(l.clone()).or_default() += 1;
        }
    });
    out
}

/// Where the cursor and the count are: their values where known, and `p - z * n`, counted from where the region starts.
#[derive(Clone, PartialEq, Debug)]
struct Pair {
    p: Option<i64>,
    n: Option<i64>,
    d: Option<i64>,
}

fn meet(a: &Pair, b: &Pair) -> Pair {
    let one = |x: Option<i64>, y: Option<i64>| x.filter(|_| x == y);
    Pair { p: one(a.p, b.p), n: one(a.n, b.n), d: one(a.d, b.d) }
}

struct Cursor<'a> {
    p: &'a str,
    n: &'a str,
    z: i64,
    base: Lin,
    cx: &'a Cx,
}

impl Cursor<'_> {
    /// What `s` does to the pair; `None` when it sets the cursor to something else.
    fn passes(&self, s: &S, t: &mut Pair) -> bool {
        if let Some((x, c)) = step_of(s, self.cx) {
            if x == self.p {
                t.p = t.p.map(|v| v + c);
                t.d = t.d.map(|v| v + c);
                return true;
            }
            if x == self.n {
                t.n = t.n.map(|v| v + c);
                t.d = t.d.map(|v| v - self.z * c);
                return true;
            }
        }
        for e in own(s) {
            let w = writes(&[S::Expr(e.clone())]).0;
            if w.contains(self.p) {
                return false;
            }
            if w.contains(self.n) {
                t.n = match s {
                    S::Expr(E::Asg("=", _, v)) => match &**v {
                        E::Num(v, _) => Some(*v),
                        _ => None,
                    },
                    _ => None,
                };
                t.d = t.p.and_then(|p| Some(p - self.z * t.n?)).filter(|_| t.n.is_some());
            }
        }
        true
    }
    /// The cursor said with the count.
    fn value(&self, d: i64) -> E {
        let sum = self.base.clone().add(&Lin { t: vec![(id(self.n), self.z)], c: d }, 1);
        let ty = self.cx.vars[self.p].clone();
        let mut rest = sum.clone();
        let pointer = |e: &E| matches!(e, E::Un("&", _)) || self.cx.ty(e).map_or(false, |t| t.ptr > 0 || !t.dims.is_empty());
        cast(ty, match sum.t.iter().position(|t| t.1 == 1 && pointer(&t.0)) {
            Some(k) => bin("+", cast(Ty::to("s8"), rest.t.remove(k).0), rest.show()),
            None => sum.show(),
        })
    }
}

/// Rewrites a statement's own expressions, not those of its arms.
fn in_own(s: &mut S, f: &mut dyn FnMut(E) -> E) {
    let hold: Vec<Vec<S>> = bodies_mut(s).into_iter().map(std::mem::take).collect();
    let mut one = vec![std::mem::replace(s, S::Break)];
    map_body(&mut one, f);
    *s = one.remove(0);
    for (x, y) in bodies_mut(s).into_iter().zip(hold) {
        *x = y;
    }
}

/// Where a pointer is, said with the locals as they are now, and what the count holds where that is known.
#[derive(Clone, PartialEq)]
struct Place {
    n: String,
    z: i64,
    at: Option<Lin>,
    count: Option<i64>,
}

impl Place {
    /// The place as `base + z * n + c`.
    fn on_count(&self) -> Option<Lin> {
        let at = self.at.clone()?;
        match at.coef(&self.n) {
            k if k == self.z => Some(at),
            0 => Some(at.add(&Lin { t: vec![(id(&self.n), self.z)], c: -self.z * self.count? }, 1)),
            _ => None,
        }
    }
    fn meet(a: &Place, b: &Place) -> Place {
        let sorted = |x: Option<Lin>| x.map(|mut l| {
            l.t.sort_by_key(|t| show(&t.0));
            l
        });
        let (x, y) = (sorted(a.on_count()), sorted(b.on_count()));
        let at = if a.at == b.at { a.at.clone() } else if x == y { x } else { None };
        Place { at, count: a.count.filter(|_| a.count == b.count), ..a.clone() }
    }
    fn passes(&mut self, s: &S, p: &str, cx: &Cx) {
        if let Some((x, c)) = step_of(s, cx) {
            if x == p {
                self.at = self.at.take().map(|l| l.add(&Lin { t: vec![], c }, 1));
                return;
            }
            if x == self.n {
                self.at = self.at.take().map(|l| {
                    let k = l.coef(&x);
                    l.add(&Lin { t: vec![], c: -k * c }, 1)
                });
                self.count = self.count.map(|v| v + c);
                return;
            }
        }
        let gone: Names = super::c_tree::own(s).into_iter().flat_map(|e| writes(&[S::Expr(e.clone())]).0).collect();
        if gone.contains(&self.n) {
            // the pointer stays where it is: the old count goes out of what says so
            let (k, was) = (self.at.as_ref().map_or(0, |l| l.coef(&self.n)), self.count);
            if k != 0 {
                self.at = was.and_then(|v| Some(self.at.take()?.add(&Lin { t: vec![(id(&self.n), 1)], c: -v }, -k)));
            }
            self.count = match s {
                S::Expr(E::Asg("=", x, v)) if **x == id(&self.n) => cx.lin(v).constant(),
                _ => None,
            };
        }
        if gone.contains(p) {
            self.at = match s {
                S::Expr(E::Asg("=", x, v)) if **x == id(p) && pure(v) && !uses(v, p) => Some(place_of(v, cx)).filter(|l| !l.t.iter().any(|t| cx.loads(&t.0))),
                _ => None,
            };
        } else if self.at.as_ref().map_or(false, |l| l.t.iter().any(|t| gone.iter().any(|g| *g != self.n && uses(&t.0, g)))) {
            self.at = None;
        }
    }
}

/// An address as a sum, with the rows of an array of arrays taken apart: `&r->t[i][k]`, `r->t[i]`.
fn place_of(v: &E, cx: &Cx) -> Lin {
    fn at(x: &E, cx: &Cx) -> Option<Lin> {
        match x {
            E::Index(a, k) if matches!(**a, E::Index(..)) && cx.ty(a).map_or(false, |t| !t.dims.is_empty()) => Some(at(a, cx)?.add(&cx.lin(k).scale(cx.unit.size(&cx.ty(x)?)?), 1)),
            x => Some(cx.address(x)?.0),
        }
    }
    match v {
        E::Un("&", x) => at(x, cx),
        x if cx.ty(x).map_or(false, |t| !t.dims.is_empty()) => at(x, cx),
        _ => None,
    }
    .unwrap_or_else(|| cx.lin(v))
}

/// The element `at` says, as the source's own types write it.
fn typed_place(at: &Lin, row: &Ty, cx: &Cx) -> Option<E> {
    let (k, (base, _)) = at.t.iter().enumerate().find(|(_, t)| t.1 == 1 && (matches!(t.0, E::Un("&", _)) || cx.ty(&t.0).map_or(false, |t| t.ptr > 0 || !t.dims.is_empty())))?;
    let mut rest = at.clone();
    rest.t.remove(k);
    let (place, ty) = match base {
        E::Un("&", x) => ((**x).clone(), cx.ty(x)?),
        x => {
            let ty = cx.ty(x)?;
            if !ty.dims.is_empty() {
                (x.clone(), ty)
            } else {
                // `r->rows[i]`, or `r[i].x`
                let one = ty.inner()?;
                let z = cx.unit.size(&one).filter(|z| *z > 0)?;
                if rest.t.iter().any(|t| t.1 % z == 0) || !(0..z).contains(&rest.c) || rest.t.is_empty() && one == *row {
                    (x.clone(), Ty { dims: vec![-1], ..one })
                } else {
                    (un("*", x.clone()), one)
                }
            }
        }
    };
    navigate(cx, place, &ty, &rest, Some((row, Use::Write)), &|e| e.clone())
}

/// `e` with the pointer `p` written as the element `at` says.
fn element(e: &E, p: &str, at: &Lin, cx: &Cx) -> Option<E> {
    let row = cx.vars[p].inner()?;
    let z = cx.unit.size(&row)?;
    let put = |by: i64| typed_place(&at.clone().add(&Lin { t: vec![], c: by * z }, 1), &row, cx);
    let me = |x: &E| *x == id(p);
    // `(T *) ((s8 *) p + 0x20)`
    if let E::Cast(t, x) = e {
        let l = cx.lin(x);
        if *t == cx.vars[p] && uses(x, p) && l.coef(p) == 1 && l.c % z == 0 && l.t.iter().all(|(a, k)| *a == id(p) || k % z == 0 && !uses(a, p)) {
            let more = Lin { t: l.t.iter().filter(|t| t.0 != id(p)).cloned().collect(), c: l.c };
            return Some(un("&", typed_place(&at.clone().add(&more, 1), &row, cx)?));
        }
    }
    Some(match e {
        x if me(x) => un("&", put(0)?),
        E::Un("*", x) if me(x) => put(0)?,
        E::Mem(x, m, true) if me(x) => E::Mem(Box::new(put(0)?), m.clone(), false),
        E::Bin("+", x, k) if me(x) && matches!(**k, E::Num(..)) => un("&", put(cx.lin(k).constant()?)?),
        E::Index(x, k) if me(x) => {
            let mut at = at.clone().add(&cx.lin(k).scale(z), 1);
            at.t.retain(|t| t.1 != 0);
            typed_place(&at, &row, cx)?
        }
        x => {
            let mut good = true;
            let new = map_kids(x.clone(), &mut |k| match element(&k, p, at, cx) {
                Some(new) => new,
                None => {
                    good = false;
                    k
                }
            });
            return good.then_some(new);
        }
    })
}

/// `p = &t[i][k]; for (..) { .. p->x ..; p++; k++; if (k == 30) { p = t[i]; k = 0; } }`: a pointer that is wherever a count
/// says, also where both are set again, is read as `t[i][k].x`. Everything else stays. Whether there was one.
pub fn on_the_count(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let own = |n: &str| cx.is_local(n) && !keep.contains(n);
    let mut any = false;
    each_expr(body, &mut |e| any |= matches!(e, E::Cast(t, _) if t.quals.contains("volatile")));
    if any {
        return false;
    }
    for _ in 0..20 {
        let mut steps: Vec<(String, i64)> = vec![];
        each(body, &mut |s| steps.extend(step_of(s, cx)));
        let of = |x: &str| steps.iter().filter(|s| s.0 == x).map(|s| s.1).collect::<Vec<_>>();
        let mut names: Vec<&String> = steps.iter().map(|s| &s.0).filter(|n| own(n) && cx.vars[*n].dims.is_empty()).collect();
        names.sort();
        names.dedup();
        let mut best: Option<((bool, i64), Vec<S>)> = None;
        for p in names.iter().filter(|p| cx.vars[**p].ptr > 0) {
            let mine = of(p);
            for n in names.iter().filter(|n| cx.vars[**n].ptr == 0 && matches!(cx.unit.plain(&cx.vars[**n]).base.as_str(), "s32" | "u32" | "int")) {
                let one = of(n).into_iter().min_by_key(|c| c.abs()).unwrap_or(0);
                if one == 0 || mine[0] % one != 0 || mine[0] == 0 {
                    continue;
                }
                let z = mine[0] / one;
                let mut new = body.clone();
                together(&mut new, p, n, cx);
                let start = Place { n: n.to_string(), z, at: None, count: None };
                let mut bad = false;
                let followed = follow(&mut new, start, Place::meet, &mut |s, t, last| {
                    let was = t.on_count();
                    let moves = step_of(s, cx).map_or(false, |x| x.0 == **p) || matches!(s, S::Expr(E::Asg("=", x, _)) if **x == id(p));
                    t.passes(s, p, cx);
                    if !last || moves || !super::c_tree::own(s).iter().any(|e| uses(e, p)) {
                        return;
                    }
                    let Some(l) = was else {
                        bad = true;
                        return;
                    };
                    in_own(s, &mut |e| match element(&e, p, &l, cx) {
                        Some(new) => new,
                        None => {
                            bad = true;
                            e
                        }
                    });
                });
                if bad || !followed {
                    continue;
                }
                fn strip(b: &mut Vec<S>, p: &str, cx: &Cx) {
                    b.retain(|s| step_of(s, cx).map_or(true, |x| x.0 != p) && !matches!(s, S::Expr(E::Asg("=", x, _)) if **x == id(p)));
                    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| strip(b, p, cx)));
                }
                strip(&mut new, p, cx);
                if count(&new, p) > 0 {
                    continue;
                }
                let row = cx.vars[*p].inner().and_then(|t| cx.unit.size(&t)).unwrap_or(0);
                let rank = (z != row, z.abs());
                if best.as_ref().map_or(true, |b| rank < b.0) {
                    best = Some((rank, new));
                }
            }
        }
        let Some((_, new)) = best else { break };
        *body = new;
        any = true;
    }
    any
}

/// `n += 1;` moves down to the cursor's own step when nothing between reads the count: the element is written before both.
fn together(b: &mut Vec<S>, p: &str, n: &str, cx: &Cx) {
    for s in b.iter_mut() {
        for x in bodies_mut(s) {
            together(x, p, n, cx);
        }
    }
    let mut k = 0;
    while k < b.len() {
        if step_of(&b[k], cx).map_or(false, |x| x.0 == n) {
            let mut read = false;
            for j in k + 1..b.len() {
                if step_of(&b[j], cx).map_or(false, |x| x.0 == p) {
                    if read {
                        let s = b.remove(k);
                        b.insert(j, s);
                    }
                    break;
                }
                let one = std::slice::from_ref(&b[j]);
                let mut jumps = false;
                each(one, &mut |s| jumps |= matches!(s, S::Goto(_) | S::Label(_) | S::Break | S::Continue | S::Return(_) | S::Loop(_) | S::Case(_) | S::Default));
                if jumps || count(one, n) > 0 {
                    break;
                }
                read |= count(one, p) > 0;
            }
        }
        k += 1;
    }
}

/// The steps of `p`, and how many of them stand beside one of `n`.
fn beside(b: &[S], p: &str, n: &str, cx: &Cx, out: &mut (usize, usize)) {
    for (k, s) in b.iter().enumerate() {
        if step_of(s, cx).map_or(false, |x| x.0 == p) {
            out.0 += 1;
            let plain = |s: &&S| step_of(s, cx).is_some() || matches!(s, S::Label(_));
            let near = b[k + 1..].iter().take_while(plain).chain(b[..k].iter().rev().take_while(plain));
            out.1 += near.filter_map(|s| step_of(s, cx)).any(|x| x.0 == n) as usize;
        }
        for x in bodies(s) {
            beside(x, p, n, cx, out);
        }
    }
}

/// `v = i * 2; do { .. (v + i) * 4 ..; i += 1; v = i * 2; } while (..);`: a local that is only ever set to one product of
/// another, and set again after every change of it before it is read, is that product wherever it is read.
pub fn mirrored(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let word = |n: &str| cx.is_local(n) && !keep.contains(n) && cx.vars.get(n).map_or(false, |t| t.ptr == 0 && t.dims.is_empty() && matches!(cx.unit.plain(t).base.as_str(), "s32" | "u32"));
    let mut sets: BTreeMap<String, (usize, Option<E>)> = BTreeMap::new();
    each_expr(body, &mut |e| {
        let (n, v) = match e {
            E::Asg("=", a, v) => (a, Some((**v).clone())),
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--", a) => (a, None),
            _ => return,
        };
        if let E::Id(n) = &**n {
            sets.entry(n.clone()).and_modify(|x| *x = (x.0 + 1, x.1.take().filter(|x| v.as_ref().map_or(false, |v| cx.lin(v) == cx.lin(x))))).or_insert((1, v));
        }
    });
    for (v, (times, by)) in sets {
        let Some(by) = by.filter(|_| times > 1 && word(&v)) else { continue };
        let l = cx.lin(&by);
        let [(E::Id(x), k)] = &l.t[..] else { continue };
        if *k == 1 || *x == v || !word(x) || cx.loads(&by) {
            continue;
        }
        let set = |s: &S| matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&v));
        let mut bad = false;
        // (a set anywhere but in a statement of its own isn't followed)
        let mut plain = 0;
        each(body, &mut |s| plain += set(s) as usize);
        let followed = follow(body, false, |a, b| *a && *b, &mut |s, holds, _| {
            if set(s) {
                *holds = true;
                return;
            }
            let changes = own(s).iter().any(|e| writes(&[S::Expr((*e).clone())]).0.contains(x));
            bad |= own(s).iter().any(|e| uses(e, &v)) && (!*holds || changes);
            *holds &= !changes;
        });
        if !followed || bad || plain != times {
            continue;
        }
        fn strip(b: &mut Vec<S>, set: &dyn Fn(&S) -> bool) {
            b.retain(|s| !set(s));
            b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| strip(b, set)));
        }
        strip(body, &set);
        map_body(body, &mut |e| subst(e, &v, &by));
    }
}

/// `p = t; n = 0; for (;;) { if (a) { *p = 1; p++; n++; } else { .. p++; n++; } }`: `t[n]` for `*p`. The cursor and the
/// count move together on every way through, or the cursor started at `&t[n]`.
pub fn lockstep(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let own = |n: &str| cx.is_local(n) && !keep.contains(n);
    fn known(s: &S, now: &mut BTreeMap<String, i64>, cx: &Cx) {
        if let Some((x, c)) = step_of(s, cx) {
            if let Some(v) = now.get_mut(&x) {
                *v += c;
            }
            return;
        }
        let gone = writes(std::slice::from_ref(s)).0;
        now.retain(|x, _| !gone.contains(x));
        match s {
            S::Expr(E::Asg("=", x, v)) => {
                if let (E::Id(x), E::Num(v, _)) = (&**x, &**v) {
                    now.insert(x.clone(), *v);
                }
            }
            // `if (n != 0) return n;`
            S::If(E::Bin("!=", x, v), a, b) if ends(a) && b.is_empty() => {
                if let (E::Id(x), E::Num(v, _)) = (&**x, &**v) {
                    now.insert(x.clone(), *v);
                }
            }
            S::Label(_) | S::Case(_) | S::Default => now.clear(),
            _ => {}
        }
    }
    /// One cursor written with its count. Whether there was one.
    fn go(b: &mut Vec<S>, mut now: BTreeMap<String, i64>, whole: &Whole, cx: &Cx, own: &dyn Fn(&str) -> bool) -> bool {
        for k in 0..b.len() {
            if let Some(new) = one(b, k, &now, whole, cx, own) {
                b.splice(k.., new);
                return true;
            }
            let mut inner = now.clone();
            if !matches!(b[k], S::If(..) | S::Block(_)) {
                let gone = writes(std::slice::from_ref(&b[k])).0;
                inner.retain(|x, _| !gone.contains(x));
            }
            if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, inner.clone(), whole, cx, own)) {
                return true;
            }
            known(&b[k], &mut now, cx);
        }
        false
    }
    /// The list from `k` on without the cursor `b[k]` sets.
    fn one(b: &[S], k: usize, now: &BTreeMap<String, i64>, whole: &Whole, cx: &Cx, own: &dyn Fn(&str) -> bool) -> Option<Vec<S>> {
        let S::Expr(E::Asg("=", x, from)) = &b[k] else { return None };
        let E::Id(p) = &**x else { return None };
        if !own(p) || cx.vars.get(p).map_or(true, |t| t.ptr == 0 || !t.dims.is_empty()) || !pure(from) || cx.loads(from) || uses(from, p) {
            return None;
        }
        // as far as the cursor is set again
        let sets = |s: &S| matches!(s, S::Expr(E::Asg("=", y, _)) if **y == id(p)) && step_of(s, cx).is_none();
        let end = b[k + 1..].iter().position(sets).map_or(b.len(), |n| k + 1 + n);
        let region = &b[k + 1..end];
        // the rest of the function reads it only after setting it: every use is in a part that this list sets
        let first = b.iter().position(sets)?;
        if whole.names.get(p) != Some(&count(&b[first..], p)) || !region.iter().any(|s| matches!(s, S::Loop(_))) {
            return None;
        }
        // nothing jumps in, or past where the cursor is set again
        let (here, rest) = (jumps(region), jumps(&b[end..]));
        let mut inside = false;
        each(region, &mut |s| inside |= matches!(s, S::Label(l) if whole.jumps.get(l) != here.get(l)));
        each(&b[end..], &mut |s| inside |= matches!(s, S::Label(l) if whole.jumps.get(l) != rest.get(l)));
        if inside {
            return None;
        }
        let written = writes(region).0;
        let at = cx.lin(from);
        let mut steps: Vec<(String, i64)> = vec![];
        each(region, &mut |s| steps.extend(step_of(s, cx)));
        let mine: Vec<i64> = steps.iter().filter(|s| s.0 == *p).map(|s| s.1).collect();
        if mine.is_empty() {
            return None;
        }
        let mut counts: Vec<String> = steps.iter().map(|s| s.0.clone()).filter(|n| n != p && own(n) && cx.vars[n].ptr == 0 && matches!(cx.unit.plain(&cx.vars[n]).base.as_str(), "s32" | "u32")).collect();
        counts.sort();
        counts.dedup();
        let mut best: Option<((bool, usize, usize), Vec<S>)> = None;
        for n in counts {
            let by = at.coef(&n);
            // (one step in every pass is an induction like any other)
            if mine.len() < 2 && by == 0 {
                continue;
            }
            let one = steps.iter().filter(|s| s.0 == n).map(|s| s.1).min_by_key(|c| c.abs())?;
            let z = if by != 0 { by } else { mine[0] / one };
            if z == 0 || mine.iter().any(|c| c % z != 0) {
                continue;
            }
            let base = Lin { t: at.t.iter().filter(|t| t.0 != id(&n)).cloned().collect(), c: at.c };
            if base.t.iter().any(|t| written.iter().any(|w| uses(&t.0, w))) {
                continue;
            }
            let c = Cursor { p, n: &n, z, base, cx };
            let mut new = region.to_vec();
            together(&mut new, p, &n, cx);
            let start = now.get(&n).copied();
            let start = Pair { p: Some(0).filter(|_| by == 0), n: start, d: if by != 0 { Some(0) } else { start.map(|v| -z * v) } };
            let (mut bad, mut apart) = (false, 0);
            let followed = follow(&mut new, start, meet, &mut |s, t, last| {
                let (step, was) = (step_of(s, cx).map_or(false, |x| x.0 == *p), t.d);
                bad |= !c.passes(s, t);
                if !last || step {
                    return;
                }
                let read = super::c_tree::own(s).iter().any(|e| uses(e, p));
                if read {
                    let Some(d) = was else {
                        bad = true;
                        return;
                    };
                    apart += (d != 0) as usize;
                    let now = c.value(d);
                    in_own(s, &mut |e| subst(e, p, &now));
                }
            });
            if bad || !followed {
                continue;
            }
            let mut near = (0, 0);
            beside(region, p, &n, cx, &mut near);
            fn strip(b: &mut Vec<S>, p: &str, cx: &Cx) {
                b.retain(|s| step_of(s, cx).map_or(true, |x| x.0 != p));
                b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| strip(b, p, cx)));
            }
            strip(&mut new, p, cx);
            if count(&new, p) > 0 {
                continue;
            }
            let rank = (by == 0, near.0 - near.1, apart);
            if best.as_ref().map_or(true, |b| rank < b.0) {
                best = Some((rank, new));
            }
        }
        let mut new = best?.1;
        new.extend_from_slice(&b[end..]);
        Some(new)
    }
    for _ in 0..40 {
        let mut whole = Whole { names: BTreeMap::new(), jumps: jumps(body) };
        each_expr(body, &mut |e| {
            if let E::Id(n) = e {
                *whole.names.entry(n.clone()).or_default() += 1;
            }
        });
        if !go(body, BTreeMap::new(), &whole, cx, &own) {
            break;
        }
    }
}

/// `do { .. more = n < end; .. } while (more != 0);`, every way to the test setting the flag to the same comparison and
/// nothing changing what it compares: the loop tests the comparison.
pub fn latches(body: &mut Vec<S>, cx: &Cx, keep: &Names) -> bool {
    let mut done = false;
    let mut sets: BTreeMap<String, Vec<Option<E>>> = BTreeMap::new();
    each_expr(body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                sets.entry(n.clone()).or_default().push(Some((**v).clone()).filter(|v| *op == "=" && pure(v) && !cx.loads(v)));
            }
        }
        E::Post(_, a) | E::Un("++" | "--" | "&", a) => sets.entry(show(a)).or_default().push(None),
        _ => {}
    });
    fn tested(b: &[S], f: &str) -> bool {
        b.iter().any(|s| {
            let test = |s: Option<&S>| matches!(s, Some(S::If(c, x, y)) if *x == [S::Break] && y.is_empty() && uses(c, f));
            matches!(s, S::Loop(b) if test(b.first()) || test(b.last())) || bodies(s).into_iter().any(|b| tested(b, f))
        })
    }
    fn put(e: E, f: &str, v: &E) -> E {
        match e {
            E::Bin("!=", a, z) if *a == id(f) && *z == num(0) => v.clone(),
            E::Bin("==", a, z) if *a == id(f) && *z == num(0) => not(v),
            E::Id(ref n) if n == f => v.clone(),
            e => map_kids(e, &mut |k| put(k, f, v)),
        }
    }
    for (f, v) in sets {
        let Some(Some(test)) = v.first().cloned() else { continue };
        let same = v.len() > 1 && v.iter().all(|x| x.as_ref() == Some(&test));
        // a local whose address is known can change in any call
        let mut known = false;
        each_expr(body, &mut |e| known |= matches!(e, E::Un("&", a) if matches!(&**a, E::Id(n) if uses(&test, n))));
        let compares = matches!(&test, E::Bin("<" | ">" | "<=" | ">=" | "==" | "!=", ..));
        if !same || known || !compares || uses(&test, &f) || !cx.is_local(&f) || keep.contains(&f) || cx.func_params.contains(&f) || !tested(body, &f) {
            continue;
        }
        let mut new = body.clone();
        let mut bad = false;
        let both = |a: &bool, b: &bool| *a && *b;
        let followed = follow(&mut new, false, both, &mut |s, holds, last| {
            if matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(&f)) {
                *holds = true;
                return;
            }
            let was = *holds;
            for e in own(s) {
                let w = writes(&[S::Expr(e.clone())]).0;
                *holds &= !w.iter().any(|n| uses(&test, n));
            }
            if last && own(s).iter().any(|e| uses(e, &f)) {
                bad |= !was;
                if let S::If(c, ..) = s {
                    *c = put(c.clone(), &f, &test);
                } else {
                    bad = true;
                }
            }
        });
        if bad || !followed {
            continue;
        }
        fn strip(b: &mut Vec<S>, f: &str) {
            b.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if **a == id(f)));
            b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| strip(b, f)));
        }
        strip(&mut new, &f);
        if count(&new, &f) == 0 {
            *body = new;
            done = true;
        }
    }
    done
}

/// `for (;;) { if (a) { ..; if (b) { i++; continue; } } else { ..; goto next; next: i++; continue; } break; }`: a loop whose
/// end is a `break` and whose arms go on. The arms break and the end goes on: `if (!b) break;`.
pub fn go_on_at_the_end(body: &mut Vec<S>, cx: &Cx) {
    /// Whether control can come to the end of the list by a `continue` there, once the end is one.
    fn on(b: &[S]) -> bool {
        match b.last() {
            Some(S::Continue) => true,
            Some(S::If(_, x, y)) => on(x) || on(y),
            Some(S::Block(x)) => on(x),
            _ => false,
        }
    }
    fn turn(b: &mut Vec<S>) {
        match b.last_mut() {
            Some(S::Continue) => {
                b.pop();
            }
            Some(S::If(c, x, y)) => {
                turn(x);
                turn(y);
                if x.is_empty() && !y.is_empty() {
                    *c = not(c);
                    std::mem::swap(x, y);
                }
            }
            Some(S::Block(x)) => turn(x),
            Some(S::Break | S::Return(_) | S::Goto(_)) => {}
            _ => b.push(S::Break),
        }
    }
    /// `next: i++; continue;`, and the jumps to it.
    fn copies(b: &[S], cx: &Cx, out: &mut Vec<(String, Vec<S>)>) {
        for (k, s) in b.iter().enumerate() {
            if let (S::Label(l), true) = (s, b.len() <= k + 3 && b.last() == Some(&S::Continue)) {
                let own = &b[k + 1..];
                if own[..own.len() - 1].iter().all(|s| step_of(s, cx).is_some()) {
                    out.push((l.clone(), own.to_vec()));
                }
            }
            if let S::If(_, x, y) = s {
                copies(x, cx, out);
                copies(y, cx, out);
            }
        }
    }
    fn paste(b: &mut Vec<S>, l: &str, by: &[S]) {
        while let Some(k) = b.iter().position(|s| matches!(s, S::Goto(g) if g == l)) {
            b.splice(k..=k, by.iter().cloned());
        }
        for s in b.iter_mut() {
            if let S::If(_, x, y) = s {
                paste(x, l, by);
                paste(y, l, by);
            }
        }
    }
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            go_on_at_the_end(b, cx);
        }
        let S::Loop(b) = s else { continue };
        let mut labels = vec![];
        copies(b, cx, &mut labels);
        for (l, by) in labels {
            paste(b, &l, &by);
        }
        if b.last() == Some(&S::Break) && on(&b[..b.len() - 1]) {
            b.pop();
            turn(b);
        }
    }
}

/// Arms that all jump to one label below them, some past a test of their own, as one `if .. else if`:
/// `if (a) { A; goto on; } if (b) { if (c) { B; goto on; } return 8; } C; on:`. Returns whether anything changed.
pub fn one_way_on(body: &mut Vec<S>) -> bool {
    fn to(b: &[S]) -> Option<&String> {
        match b.last() {
            Some(S::Goto(l)) => Some(l),
            _ => None,
        }
    }
    fn renamed(b: &mut [S], from: &str, l: &str) {
        for s in b {
            if matches!(s, S::Goto(g) if g == from) {
                *s = S::Goto(l.into());
            }
            for x in bodies_mut(s) {
                renamed(x, from, l);
            }
        }
    }
    /// `x: v = 0; on:`: the labels one statement above another.
    fn above(b: &[S], out: &mut Vec<(String, S, String)>) {
        for w in b.windows(3) {
            if let [S::Label(x), s @ S::Expr(E::Asg("=", a, v)), S::Label(l)] = w {
                if matches!((&**a, &**v), (E::Id(_), E::Num(..) | E::Id(_))) {
                    out.push((x.clone(), s.clone(), l.clone()));
                }
            }
        }
        b.iter().for_each(|s| bodies(s).into_iter().for_each(|b| above(b, out)));
    }
    fn paste(b: &mut Vec<S>, x: &str, s: &S, l: &str) {
        let mut k = 0;
        while k < b.len() {
            if matches!(&b[k], S::Goto(g) if g == x) {
                b.splice(k..=k, [s.clone(), S::Goto(l.into())]);
                k += 1;
            } else {
                bodies_mut(&mut b[k]).into_iter().for_each(|b| paste(b, x, s, l));
            }
            k += 1;
        }
    }
    fn go(b: &mut Vec<S>) -> bool {
        for s in b.iter_mut() {
            if bodies_mut(s).into_iter().any(go) {
                return true;
            }
        }
        let labelled = |b: &[S]| {
            let mut y = false;
            each(b, &mut |s| y |= matches!(s, S::Label(_) | S::Case(_) | S::Default));
            y
        };
        for k in 0..b.len() {
            let S::If(c, x, y) = &b[k] else { continue };
            if !y.is_empty() {
                continue;
            }
            let (c, x) = (c.clone(), x.clone());
            let Some(l) = to(&x).cloned() else { continue };
            // the label further down in this list: what stands between is the other arm
            if let Some(m) = b.iter().position(|s| matches!(s, S::Label(g) if *g == l)).filter(|m| *m > k) {
                if labelled(&b[k + 1..m]) {
                    continue;
                }
                let rest: Vec<S> = b.splice(k + 1..m, []).collect();
                let mut x = x;
                x.pop();
                b[k] = if x.is_empty() { S::If(not(&c), rest, vec![]) } else { S::If(c, x, rest) };
                return true;
            }
            let rest = &b[k + 1..];
            if rest.is_empty() || labelled(rest) {
                continue;
            }
            // `if (c) goto on; A; goto on;`
            if x.len() == 1 && to(rest) == Some(&l) && rest.len() > 1 {
                let mut rest: Vec<S> = b.splice(k + 1.., []).collect();
                rest.pop();
                b[k] = S::If(not(&c), rest, vec![]);
                b.push(S::Goto(l));
                return true;
            }
            // `if (c) { A; goto on; } return 8;`
            if matches!(rest, [S::Return(_)] | [_, S::Return(_)]) {
                let rest: Vec<S> = b.splice(k + 1.., []).collect();
                b[k] = S::If(not(&c), rest, vec![]);
                b.extend(x);
                return true;
            }
        }
        false
    }
    let mut done = false;
    for _ in 0..200 {
        // `a: b:` is one place
        let mut twice: Option<(String, String)> = None;
        fn pair(b: &[S], out: &mut Option<(String, String)>) {
            for w in b.windows(2) {
                if let [S::Label(x), S::Label(y)] = w {
                    *out = Some((x.clone(), y.clone()));
                }
            }
            b.iter().for_each(|s| bodies(s).into_iter().for_each(|b| pair(b, out)));
        }
        pair(body, &mut twice);
        if let Some((x, l)) = twice {
            renamed(body, &x, &l);
            fn strip(b: &mut Vec<S>, x: &str) {
                b.retain(|s| !matches!(s, S::Label(g) if g == x));
                b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| strip(b, x)));
            }
            strip(body, &x);
            done = true;
            continue;
        }
        let mut near = vec![];
        above(body, &mut near);
        let own = jumps(body);
        if let Some((x, s, l)) = near.into_iter().find(|x| own.contains_key(&x.0)) {
            paste(body, &x, &s, &l);
            done = true;
            continue;
        }
        if !go(body) {
            break;
        }
        done = true;
    }
    done
}

/// `j = x; if (x != -1) { do { ..; j -= 1; } while (j != -1); }` is `j = x + 1; while (j--) { .. }`: only that counts to -1.
pub fn count_down(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    let minus = |e: &E| cx.lin(e).constant() == Some(-1);
    for s in body.iter_mut() {
        for b in bodies_mut(s) {
            count_down(b, cx, keep);
        }
    }
    let mut k = 0;
    while k < body.len() {
        let found = (|| {
            let S::If(E::Bin("!=", g, m), a, none) = &body[k] else { return None };
            let S::Loop(b) = a.last()? else { return None };
            let [inner @ .., S::If(E::Bin("==", j, n), brk, rest)] = &b[..] else { return None };
            let E::Id(j) = &**j else { return None };
            // its step, or only others after it
            let at = inner.iter().rposition(|s| step_of(s, cx).map_or(true, |x| x.0 == *j))?;
            let (step, mut inner) = (&inner[at], inner.to_vec());
            inner.remove(at);
            let inner = &inner[..];
            if !none.is_empty() || !minus(m) || !minus(n) || *brk != [S::Break] || !rest.is_empty() || step_of(step, cx) != Some((j.clone(), -1)) || !cx.is_local(j) || keep.contains(j) {
                return None;
            }
            if count(inner, j) > 0 || has_continue(inner) {
                return None;
            }
            // where it is set: first in the arm, or above the test
            let is = |s: &S| matches!(s, S::Expr(E::Asg("=", x, v)) if **x == id(j) && pure(v));
            let within = a[..a.len() - 1].iter().position(is);
            let above = body[..k].iter().rposition(is).filter(|p| within.is_none() && body[p + 1..k].iter().all(|s| matches!(s, S::Expr(e) if !uses(e, j))));
            let v = match (within, above) {
                (Some(p), _) => &a[p],
                (_, Some(p)) => &body[p],
                _ => return None,
            };
            let S::Expr(E::Asg(_, _, v)) = v else { return None };
            // the test is of the same value, or of the counter itself
            let mut g = &**g;
            while let E::Cast(t, x) = g {
                if t.ptr > 0 || cx.unit.size(t) != Some(4) || cx.ty(x).map_or(true, |t| t.is_float()) {
                    break;
                }
                g = x;
            }
            let same = cx.lin(g).add(&cx.lin(v), -1).constant() == Some(0) || *g == id(j) && above.is_some();
            let others: Vec<&S> = a[..a.len() - 1].iter().enumerate().filter(|x| Some(x.0) != within).map(|x| x.1).collect();
            if !same || others.iter().any(|s| count(std::slice::from_ref(s), j) > 0) || cx.loads(v) {
                return None;
            }
            let start = asg(id(j), cx.lin(v).add(&Lin { t: vec![], c: 1 }, 1).show());
            let test = S::If(bin("==", E::Post("--", Box::new(id(j))), num(0)), vec![S::Break], vec![]);
            let mut new: Vec<S> = others.into_iter().cloned().collect();
            // (what else the arm sets runs always now: it has to be read there only)
            if !new.is_empty() {
                return None;
            }
            new.push(S::Loop(std::iter::once(test).chain(inner.iter().cloned()).collect()));
            Some((above, start, new))
        })();
        if let Some((above, start, new)) = found {
            match above {
                Some(p) => {
                    body.splice(k..=k, new);
                    body[p] = start;
                }
                None => {
                    body.splice(k..=k, std::iter::once(start).chain(new));
                }
            }
        }
        k += 1;
    }
}

/// `v = b & 3; if (k < 2) { ..; v = b & 3; }` and `if (k < 2) { ..; v = b & 3; } else { v = b & 3; }`, a statement m2c found
/// in a delay slot and after the test: `if (k < 2) { .. } v = b & 3;`.
pub fn after_the_test(body: &mut Vec<S>, cx: &Cx) {
    let mut k = 0;
    while k < body.len() {
        for b in bodies_mut(&mut body[k]) {
            after_the_test(b, cx);
        }
        let set = |s: &S| match s {
            S::Expr(E::Asg("=", a, v)) if pure(v) && !uses(v, &show(a)) => match &**a {
                E::Id(n) if cx.is_local(n) => Some(n.clone()),
                _ => None,
            },
            _ => None,
        };
        let S::If(c, a, b) = &body[k] else {
            k += 1;
            continue;
        };
        let last = a.last().cloned();
        let name = last.as_ref().and_then(set);
        let (Some(last), Some(n)) = (last, name) else {
            k += 1;
            continue;
        };
        if a.len() > 1 && *b == [last.clone()] {
            if let S::If(_, a, b) = &mut body[k] {
                a.pop();
                b.clear();
            }
            body.insert(k + 1, last);
        } else if b.len() > 1 && a.len() == 1 && b.last() == Some(&last) {
            if let S::If(c, a, b) = &mut body[k] {
                b.pop();
                *a = std::mem::take(b);
                *c = not(c);
            }
            body.insert(k + 1, last);
        } else if b.is_empty() && a.len() > 1 && k > 0 && body[k - 1] == last && pure(c) && !uses(c, &n) && count(&a[..a.len() - 1], &n) == 0 {
            let mut jumps = false;
            each(&a[..a.len() - 1], &mut |s| jumps |= matches!(s, S::Goto(_) | S::Label(_)));
            // a way out of the arm would leave without it
            if !jumps && !breaks(a) && !has_continue(a) {
                if let S::If(_, a, _) = &mut body[k] {
                    a.pop();
                }
                body.remove(k - 1);
                body.insert(k, last);
            }
        }
        k += 1;
    }
}

/// `v = b & 3; .. n + (v + 3) ..; j = v + 3;` with `v` read only as `v + 3` until then: `j = (b & 3) + 3; .. n + j ..`.
pub fn one_count(body: &mut Vec<S>, cx: &Cx, keep: &Names) {
    /// `v + c` as `j`; false where `v` is read otherwise, or where the sign of `j` would change what is computed.
    fn put(e: &mut E, v: &str, sum: &Lin, j: &str, same: bool, cx: &Cx) -> bool {
        if !uses(e, v) {
            return true;
        }
        if same && cx.lin(e).add(sum, -1).constant() == Some(0) && !matches!(e, E::Cast(..)) {
            *e = id(j);
            return true;
        }
        let wide = matches!(e, E::Bin("+" | "-", ..)) && cx.ty(e).map_or(false, |t| t.ptr == 0 && t.base == "u32");
        let mut good = true;
        let new = map_kids(e.clone(), &mut |mut k| {
            good &= put(&mut k, v, sum, j, same || wide, cx);
            k
        });
        *e = new;
        good
    }
    fn go(b: &mut Vec<S>, total: &BTreeMap<String, usize>, cx: &Cx, keep: &Names) {
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|b| go(b, total, cx, keep));
        }
        let mut k = 1;
        while k < b.len() {
            let found = (|| {
                let S::Expr(E::Asg("=", j, e)) = &b[k] else { return None };
                let E::Id(j) = &**j else { return None };
                let sum = cx.lin(e);
                if sum.t.len() != 1 || sum.t[0].1 != 1 || sum.c == 0 {
                    return None;
                }
                let v = b[..k].iter().rposition(|s| matches!(s, S::Expr(E::Asg("=", v, _)) if matches!(&**v, E::Id(v) if cx.is_local(v) && *v != *j && cx.lin(&id(v)).add(&sum, -1).constant().is_some())))?;
                let S::Expr(E::Asg(_, name, from)) = &b[v] else { return None };
                let E::Id(name) = &**name else { return None };
                let (a, z) = (cx.vars.get(name)?, cx.vars.get(j)?);
                let word = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && matches!(&t.base[..], "s32" | "u32");
                if keep.contains(name) || keep.contains(j) || !word(a) || !word(z) || total.get(name) != Some(&count(&b[v..=k], name)) || count(&b[v + 1..k], j) > 0 {
                    return None;
                }
                let mut out = false;
                each(&b[v + 1..k], &mut |s| out |= matches!(s, S::Goto(_) | S::Label(_) | S::Break | S::Continue | S::Case(_) | S::Default));
                if out || writes(&b[v + 1..k]).0.contains(name) {
                    return None;
                }
                let mut new = vec![asg(id(j), bin("+", (**from).clone(), num(sum.c)))];
                let mut good = true;
                let mut rest = b[v + 1..k].to_vec();
                map_body(&mut rest, &mut |mut e| {
                    good &= put(&mut e, name, &sum, j, a.base == z.base, cx);
                    e
                });
                new.extend(rest);
                good.then_some((v, new))
            })();
            if let Some((v, new)) = found {
                b.splice(v..=k, new);
            }
            k += 1;
        }
    }
    let mut total: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| {
        if let E::Id(n) = e {
            *total.entry(n.clone()).or_default() += 1;
        }
    });
    go(body, &total, cx, keep);
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    fn said(body: &str) -> String {
        let source = cs(&format!("void f(s32 k) {{\n    s32 i;\n    s32 v;\n{body}}}\n"));
        let (unit, func) = read(&source, &[], "f").unwrap();
        let vars = [("k", "s32"), ("i", "s32"), ("v", "s32")].into_iter().map(|(n, t)| (n.to_string(), Ty::of(t))).collect();
        let cx = Cx { unit, vars, func_params: vec!["k".to_string()], little: false };
        let mut body = structure(plain_loops(func.body[2..].to_vec()));
        mirrored(&mut body, &cx, &Names::new());
        let mut out = String::new();
        print(&body, 1, &mut out);
        out
    }

    #[test]
    fn a_local_set_after_every_step_is_its_product() {
        let good = said("    i = k;\n    v = i * 2;\n    do {\n        g(v + i);\n        i += 1;\n        v = i * 2;\n    } while (i < 9);\n");
        assert!(good.contains("g(i * 2 + i);") && !good.contains('v'), "{good}");
        // read between the step and the set
        let late = said("    i = k;\n    v = i * 2;\n    do {\n        i += 1;\n        g(v + i);\n        v = i * 2;\n    } while (i < 9);\n");
        assert!(late.contains("g(v + i);"), "{late}");
        // another product on one way
        let other = said("    i = k;\n    v = i * 2;\n    do {\n        g(v + i);\n        i += 1;\n        v = i * 4;\n    } while (i < 9);\n");
        assert!(other.contains("v = i * 4;"), "{other}");
    }
}
