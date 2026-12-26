//! scaffolded_loops_plain: what a search built around a loop taken off in one child.
//!
//! ```text
//! if (N > 0) {                                      for (i = 0; i < N; i++) {
//!     s32 i; f32 top; Rec *g;                           if (top.x < 8.0f) { G.count++; }
//!     i = 0;                                 ->     }
//!     top = 8.0f; g = &G;
//!     do {
//!         do { if (p->x < top) g->count++; } while (0);
//!     } while (++i < N);
//! }
//! ```
//!
//! A search improves a draft by staging: literals and addresses in locals set above the loop, one-shot loops and phantom
//! blocks for weight, the loop's guard and its bottom test written apart. Each of these can hold the others in place, so
//! that taking one off scores worse and only all of them together reach the source. Literals and the addresses of
//! globals, held in a local that is set once, go back to where they are read; copies of a local that never changes
//! too, and one only ever loaded from the same global pointer; one-shot loops are opened; a `goto` back to a label becomes a `do`; a guarded `do` becomes a counted loop.
//!
//! What the text can't say is how the loop was spelled, so the children differ in that: the counter alone in the `for`
//! header, a `while` with the steps in the body, every step in the header; then the loops alone and the locals alone.
//! Cases (SN GCC 2.8.1 -O2): a do-while over an N64 lift's sub-steps with its speed limits in locals: 80 -> 0.
use super::c_tree::{bodies, bodies_mut, each, each_expr, map_body, map_kids, read, rewritten, subst, walk, Ty, Unit, Var, E, S};
use super::loop_tree::{frame_members, pure};
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "scaffolded_loops_plain";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 97,
    lanes: &["beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

#[derive(Clone, Copy, PartialEq)]
enum Spelling {
    Counter,
    While,
    Header,
    Left,
}

/// A `break` or `continue` that belongs to the loop around the list.
fn leaves(list: &[S], only_continue: bool) -> bool {
    list.iter().any(|s| match s {
        S::Continue => true,
        S::Break => !only_continue,
        S::Loop(_) | S::While(..) | S::Do(..) | S::For(..) => false,
        S::Switch(_, b) => leaves(b, true),
        s => bodies(s).into_iter().any(|b| leaves(b, only_continue)),
    })
}

fn gotos(body: &[S]) -> BTreeMap<String, usize> {
    let mut n = BTreeMap::new();
    each(body, &mut |s| {
        if let S::Goto(l) = s {
            *n.entry(l.clone()).or_insert(0) += 1;
        }
    });
    n
}

/// One-shot loops and blocks opened, tests that are a literal decided, statements without effect dropped.
fn opened(list: &mut Vec<S>) {
    let mut out: Vec<S> = vec![];
    for mut s in std::mem::take(list) {
        for b in bodies_mut(&mut s) {
            opened(b);
        }
        match s {
            S::Do(inner, E::Num(0, _)) if !leaves(&inner, false) => put(inner, &mut out),
            S::Block(inner) => put(inner, &mut out),
            S::If(E::Num(0, _), a, b) if !a.iter().any(|s| matches!(s, S::Label(_))) => put(b, &mut out),
            S::If(E::Num(1, _), a, b) if b.is_empty() => put(a, &mut out),
            S::Expr(e) if pure(&e) => {}
            s => out.push(s),
        }
    }
    *list = out;
}

/// Locals only ever started at a number and counted, `dead = 0; .. dead++;`: a search adds them for their weight. True when
/// any went.
fn dead_counters(body: &mut Vec<S>) -> bool {
    let counts = |e: &E| match e {
        E::Asg("=" | "+=" | "-=", a, v) if matches!(**v, E::Num(..)) => matches!(**a, E::Id(_)).then(|| (**a).clone()),
        E::Post(_, a) | E::Un("++" | "--", a) if matches!(**a, E::Id(_)) => Some((**a).clone()),
        _ => None,
    };
    let (mut own, mut read, mut counted) = (BTreeSet::new(), BTreeSet::new(), BTreeSet::new());
    each(body, &mut |s| match s {
        S::Decl(vars) => {
            for v in vars {
                let plain = v.ty.ptr == 0 && v.ty.dims.is_empty() && !v.ty.is_float() && v.storage.is_empty() && !v.ty.quals.contains("volatile");
                if plain && v.init.as_ref().map_or(true, |e| matches!(e, E::Num(..))) {
                    own.insert(v.name.clone());
                }
            }
        }
        S::Expr(e) if counts(e).is_some() => {
            if let (Some(E::Id(n)), false) = (counts(e), matches!(e, E::Asg("=", ..))) {
                counted.insert(n);
            }
        }
        _ => {}
    });
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| if let E::Id(n) = e {
        *all.entry(n.clone()).or_insert(0) += 1;
    });
    each(body, &mut |s| if let S::Expr(e) = s {
        if let Some(E::Id(n)) = counts(e) {
            *all.entry(n).or_insert(1) -= 1;
        }
    });
    // (a count in a stack object the function passes on is the callee's to read)
    read.extend(frame_members(body));
    read.extend(all.into_iter().filter(|x| x.1 > 0).map(|x| x.0));
    let names: BTreeSet<String> = own.intersection(&counted).filter(|n| !read.contains(*n)).cloned().collect();
    fn drop(list: &mut Vec<S>, gone: &dyn Fn(&S) -> bool, names: &BTreeSet<String>) {
        for s in list.iter_mut() {
            if let S::Decl(vars) = s {
                vars.retain(|v| !names.contains(&v.name));
            }
            bodies_mut(s).into_iter().for_each(|b| drop(b, gone, names));
        }
        list.retain(|s| !gone(s) && !matches!(s, S::Decl(v) if v.is_empty()));
    }
    drop(body, &|s| matches!(s, S::Expr(e) if matches!(counts(e), Some(E::Id(n)) if names.contains(&n))), &names);
    !names.is_empty()
}

/// The statements of a block in the list around it, in a block of their own only when they declare something.
fn put(inner: Vec<S>, out: &mut Vec<S>) {
    if !inner.iter().any(|s| matches!(s, S::Decl(_))) {
        return out.extend(inner);
    }
    let phantom = inner.iter().all(|s| matches!(s, S::Decl(v) if v.iter().all(|v| v.init.as_ref().map_or(true, pure))));
    if !phantom {
        out.push(S::Block(inner));
    }
}

/// `L: ...; if (c) goto L;`, the label's only jump, as a `do`.
fn backward(list: &mut Vec<S>, jumps: &BTreeMap<String, usize>) {
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            backward(b, jumps);
        }
    }
    let mut k = 0;
    while k < list.len() {
        let S::Label(l) = &list[k] else {
            k += 1;
            continue;
        };
        let l = l.clone();
        let back = |s: &S| matches!(s, S::If(_, a, b) if b.is_empty() && matches!(&a[..], [S::Goto(t)] if *t == l));
        if jumps.get(&l) == Some(&1) {
            // the label may stand before a block that holds the loop
            if let Some(S::Block(inner)) = list.get(k + 1) {
                if inner.last().is_some_and(back) {
                    let inner = inner.clone();
                    list.splice(k + 1..k + 2, inner);
                }
            }
            if let Some(end) = (k + 1..list.len()).find(|&e| back(&list[e])) {
                if !leaves(&list[k + 1..end], false) && !list[k + 1..end].iter().any(|s| matches!(s, S::Case(_) | S::Default)) {
                    let S::If(test, ..) = list[end].clone() else { unreachable!() };
                    let inner = list[k + 1..end].to_vec();
                    list.splice(k..=end, [S::Do(inner, test)]);
                    continue;
                }
            }
        }
        k += 1;
    }
    list.retain(|s| !matches!(s, S::Label(l) if !jumps.contains_key(l)));
}

/// How often each local is set, stepped or has its address taken, and its value when it is set once.
fn settings(body: &[S]) -> BTreeMap<String, (usize, Option<E>)> {
    let mut out: BTreeMap<String, (usize, Option<E>)> = BTreeMap::new();
    let mut set = |n: &str, value: Option<E>, times: usize| {
        let at = out.entry(n.to_string()).or_insert((0, None));
        at.0 += times;
        at.1 = value;
    };
    each(body, &mut |s| {
        if let S::Decl(vars) = s {
            for v in vars {
                if let Some(e) = &v.init {
                    set(&v.name, Some(e.clone()), 1);
                }
            }
        }
    });
    each_expr(body, &mut |e| match e {
        E::Asg(op, a, b) => {
            if let E::Id(n) = &**a {
                set(n, (*op == "=").then(|| (**b).clone()), if *op == "=" { 1 } else { 2 });
            }
        }
        E::Un("&" | "++" | "--", a) | E::Post(_, a) => {
            if let E::Id(n) = &**a {
                set(n, None, 2);
            }
        }
        _ => {}
    });
    // what a stack object the function passes on holds is not the local's one value
    frame_members(body).into_iter().for_each(|n| out.entry(n).or_insert((0, None)).0 += 2);
    out
}

/// A literal as a local of type `ty` holds it.
fn literal(e: &E, ty: &Ty) -> Option<E> {
    let small = ty.is_float() && !matches!(ty.base.as_str(), "f64" | "double");
    match e {
        E::Flt(t) if !small || t.ends_with(['f', 'F']) => Some(e.clone()),
        E::Flt(t) => Some(E::Flt(format!("{t}f"))),
        E::Num(v, _) if small => Some(E::Flt(format!("{v}.0f"))),
        E::Num(..) if ty.is_float() => None,
        E::Num(v, t) if ty.base == "u32" && !t.ends_with(['u', 'U']) => Some(E::Num(*v, format!("{t}U"))),
        E::Num(..) => Some(e.clone()),
        E::Un("-", a) if matches!(**a, E::Num(..) | E::Flt(_)) => Some(E::Un("-", Box::new(literal(a, ty)?))),
        _ => None,
    }
}

/// `(&x)->m` as `x.m`, `*&x` as `x`.
fn simple(e: E) -> E {
    match map_kids(e, &mut simple) {
        E::Mem(a, m, true) => match *a {
            E::Un("&", x) => E::Mem(x, m, false),
            a => E::Mem(Box::new(a), m, true),
        },
        E::Un("*", a) => match *a {
            E::Un("&", x) => *x,
            a => E::Un("*", Box::new(a)),
        },
        e => e,
    }
}

/// The locals set once to a literal, a global's address or a local that never changes, read in place.
fn in_place(body: &mut Vec<S>, unit: &Unit, params: &[Var]) {
    for _ in 0..12 {
        let mut vars: Vec<Var> = vec![];
        each(body, &mut |s| {
            if let S::Decl(v) = s {
                vars.extend(v.iter().cloned());
            }
        });
        let set = settings(body);
        let names: BTreeSet<&str> = vars.iter().map(|v| v.name.as_str()).collect();
        let still = |n: &str| match set.get(n) {
            None => params.iter().any(|p| p.name == n),
            Some((times, _)) => *times == 1 && names.contains(n),
        };
        let global = |n: &str| if names.contains(n) || params.iter().any(|p| p.name == n) { None } else { unit.globals.get(n).or_else(|| unit.given.get(n)) };
        let found = vars.iter().find_map(|v| {
            let once = vars.iter().filter(|w| w.name == v.name).count() == 1 && v.storage != "static" && v.ty.dims.is_empty();
            if !once || v.ty.quals.contains("volatile") {
                return None;
            }
            let (1, Some(value)) = set.get(&v.name)? else { return None };
            let ty = unit.plain(&v.ty);
            let value = match value {
                E::Id(n) if n != &v.name && names.contains(n.as_str()) | params.iter().any(|p| p.name == *n) => {
                    let of = vars.iter().chain(params).find(|w| w.name == *n)?;
                    (still(n) && unit.plain(&of.ty) == ty).then(|| E::Id(n.clone()))
                }
                E::Id(n) if ty.ptr > 0 => {
                    let of = unit.plain(global(n)?);
                    (of.dims.len() == 1 && of.ptr + 1 == ty.ptr && of.base == ty.base).then(|| E::Id(n.clone()))
                }
                E::Un("&", a) if ty.ptr > 0 => match &**a {
                    E::Id(n) => {
                        let of = unit.plain(global(n)?);
                        (of.dims.is_empty() && of.ptr + 1 == ty.ptr && of.base == ty.base).then(|| value.clone())
                    }
                    _ => None,
                },
                e if ty.ptr == 0 => literal(e, &ty),
                _ => None,
            }?;
            Some((v.name.clone(), value))
        });
        let Some((name, value)) = found else { return };
        gone(body, &name);
        map_body(body, &mut |e| simple(subst(unset(e, &name), &name, &value)));
    }
}

/// Locals that only ever hold one global, read as the global: `p = G; a = p->x; p = G; b = p->y;`. One set once is taken
/// only with `once`: it may be the source's own.
fn as_global(body: &mut Vec<S>, unit: &Unit, params: &[Var], once: bool) {
    let mut vars: Vec<Var> = vec![];
    each(body, &mut |s| {
        if let S::Decl(v) = s {
            vars.extend(v.iter().cloned());
        }
    });
    let members = frame_members(body);
    vars.retain(|v| !members.contains(&v.name));
    for v in &vars {
        let own = |n: &str| vars.iter().filter(|w| w.name == n).count() + params.iter().filter(|w| w.name == n).count();
        if own(&v.name) != 1 || v.storage == "static" || !v.ty.dims.is_empty() || v.ty.quals.contains("volatile") {
            continue;
        }
        let (mut sets, mut other): (Vec<E>, bool) = (v.init.iter().cloned().collect(), false);
        each_expr(body, &mut |e| match e {
            E::Asg("=", a, b) if matches!(&**a, E::Id(n) if *n == v.name) => sets.push((**b).clone()),
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("&" | "++" | "--", a) => other |= matches!(&**a, E::Id(n) if *n == v.name),
            _ => {}
        });
        let Some(E::Id(g)) = sets.first() else { continue };
        let of = unit.globals.get(g).or_else(|| unit.given.get(g)).filter(|_| own(g) == 0).map(|t| unit.plain(t));
        let same = of.is_some_and(|t| t.ptr > 0 && t == unit.plain(&v.ty));
        if other || !same || sets.iter().any(|e| e != &sets[0]) || sets.len() < if once { 1 } else { 2 } {
            continue;
        }
        gone(body, &v.name);
        map_body(body, &mut |e| subst(unset(e, &v.name), &v.name, &sets[0]));
    }
}

/// The declaration and the plain assignments of a local removed.
fn gone(list: &mut Vec<S>, name: &str) {
    list.retain(|s| !matches!(s, S::Expr(E::Asg("=", a, _)) if matches!(&**a, E::Id(n) if n == name)));
    for s in list.iter_mut() {
        if let S::Decl(vars) = s {
            vars.retain(|v| v.name != name);
        }
        for b in bodies_mut(s) {
            gone(b, name);
        }
    }
    list.retain(|s| !matches!(s, S::Decl(v) if v.is_empty()));
}

/// `a < b` or `a <= b`, however it is turned; `n != 0` is `0 < n`. An `(s32)` around a side says nothing here.
fn less(e: &E) -> Option<(&'static str, E, E)> {
    let bare = |e: &E| match e {
        E::Cast(t, a) if t.ptr == 0 && t.base == "s32" && !matches!(**a, E::Bin(..) | E::Num(..)) => (**a).clone(),
        e => e.clone(),
    };
    match e {
        E::Bin(op @ ("<" | "<="), a, b) => Some((op, bare(a), bare(b))),
        E::Bin(op @ (">" | ">="), a, b) => Some((if *op == ">" { "<" } else { "<=" }, bare(b), bare(a))),
        E::Bin("!=", a, b) if matches!(**b, E::Num(0, _)) => Some(("<", (**b).clone(), bare(a))),
        _ => None,
    }
}

/// `(p = v)` inside an expression as `v`.
fn unset(e: E, name: &str) -> E {
    match map_kids(e, &mut |k| unset(k, name)) {
        E::Asg("=", a, b) if matches!(&*a, E::Id(n) if n == name) => *b,
        e => e,
    }
}

/// `t = c + 1; c = t; } while (t < n)`, `t` read nowhere else, as `c++; } while (c < n)`.
fn own_step(body: &mut Vec<S>) {
    let mut reads: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(body, &mut |e| if let E::Id(n) = e { *reads.entry(n.clone()).or_insert(0) += 1; });
    frame_members(body).iter().for_each(|n| _ = reads.remove(n));
    fn go(list: &mut Vec<S>, reads: &BTreeMap<String, usize>, done: &mut Vec<String>) {
        for s in list.iter_mut() {
            if let S::Do(inner, test) = s {
                if let [.., S::Expr(E::Asg("=", t, sum)), S::Expr(E::Asg("=", c, copy))] = &inner[..] {
                    let bare = |e: &E| match e { E::Cast(ty, a) if ty.ptr == 0 => (**a).clone(), e => e.clone() };
                    if let (E::Id(t), E::Id(c), E::Bin("+", x, y)) = (&**t, &**c, &**sum) {
                        let mut tested = 0;
                        walk(test, &mut |e| tested += usize::from(matches!(e, E::Id(n) if n == t)));
                        let chain = bare(copy) == E::Id(t.clone()) && bare(x) == E::Id(c.clone()) && matches!(**y, E::Num(..));
                        if t != c && chain && tested > 0 && reads.get(t) == Some(&(tested + 2)) {
                            let step = if matches!(**y, E::Num(1, _)) { E::Post("++", Box::new(E::Id(c.clone()))) } else { E::Asg("+=", Box::new(E::Id(c.clone())), y.clone()) };
                            *test = subst(test.clone(), t, &E::Id(c.clone()));
                            done.push(t.clone());
                            let len = inner.len();
                            inner.splice(len - 2.., [S::Expr(step)]);
                        }
                    }
                }
            }
            for b in bodies_mut(s) {
                go(b, reads, done);
            }
        }
    }
    let mut done = vec![];
    go(body, &reads, &mut done);
    for n in &done {
        gone(body, n);
    }
}

fn named(s: &S, name: &str) -> bool {
    let mut hit = false;
    each(std::slice::from_ref(s), &mut |s| hit |= matches!(s, S::Decl(v) if v.iter().any(|v| v.name == name)));
    each_expr(std::slice::from_ref(s), &mut |e| hit |= matches!(e, E::Id(n) if n == name));
    hit
}

/// `i = 0; if (p) { ... if (n > 0) { do ...` with `i` read nowhere after: the start moved to the guard of its loop.
fn sunk(list: &mut Vec<S>) {
    let mut k = 0;
    while k < list.len() {
        let counter = match &list[k] {
            S::Expr(E::Asg("=", a, b)) if matches!(**b, E::Num(..)) => if let E::Id(n) = &**a { Some(n.clone()) } else { None },
            _ => None,
        };
        let at = counter.as_ref().and_then(|c| (k + 1..list.len()).find(|&j| named(&list[j], c)));
        if let (Some(c), Some(at)) = (counter, at) {
            let alone = !list[at + 1..].iter().any(|s| named(s, &c)) && !list[k + 1..at].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default));
            let start = list[k].clone();
            if let S::If(test, then, other) = &mut list[at] {
                let guard = matches!(then.last(), Some(S::Do(_, t)) if mentions(t, &c));
                let first = then.iter().position(|s| named(s, &c));
                if alone && other.is_empty() && !guard && !mentions(test, &c) && first.is_some_and(|j| matches!(then[j], S::If(..))) {
                    then.insert(first.unwrap_or(0), start);
                    list.remove(k);
                    continue;
                }
            }
        }
        k += 1;
    }
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            sunk(b);
        }
    }
}

/// Addresses put together from integers as elements: `(T *) (i * sizeof(T) + (s32) G)` is `&G[i]`, in one statement or in
/// two; and `*(volatile T *) p` with `p` a `T *` is `*p`.
fn elements(body: &mut Vec<S>, unit: &Unit, params: &[Var]) {
    fn joined(list: &mut Vec<S>) {
        for s in list.iter_mut() {
            for b in bodies_mut(s) {
                joined(b);
            }
        }
        let mut k = 0;
        while k + 1 < list.len() {
            let made = match (&list[k], &list[k + 1]) {
                (S::Expr(E::Asg("=", a, first)), S::Expr(E::Asg("=", b, second))) if a == b => match (&**a, &**first, &**second) {
                    (E::Id(n), E::Cast(t, sum), E::Cast(u, add)) if t == u && t.ptr > 0 && matches!(**sum, E::Bin("*", ..)) => match &**add {
                        E::Bin("+", x, y) if matches!(&**x, E::Cast(_, v) if **v == E::Id(n.clone())) && !mentions(y, n) => {
                            let whole = E::Cast(t.clone(), Box::new(E::Bin("+", sum.clone(), y.clone())));
                            Some(S::Expr(E::Asg("=", a.clone(), Box::new(whole))))
                        }
                        _ => None,
                    },
                    _ => None,
                },
                _ => None,
            };
            if let Some(s) = made {
                list.splice(k..k + 2, [s]);
            }
            k += 1;
        }
    }
    joined(body);
    let mut types: BTreeMap<String, Ty> = params.iter().map(|v| (v.name.clone(), unit.plain(&v.ty))).collect();
    each(body, &mut |s| if let S::Decl(vars) = s {
        types.extend(vars.iter().map(|v| (v.name.clone(), unit.plain(&v.ty))));
    });
    let of = |n: &str| types.get(n).cloned().or_else(|| unit.globals.get(n).or_else(|| unit.given.get(n)).map(|t| unit.plain(t)));
    fn go(e: E, unit: &Unit, of: &dyn Fn(&str) -> Option<Ty>) -> E {
        let e = map_kids(e, &mut |k| go(k, unit, of));
        match &e {
            E::Cast(t, a) if t.ptr == 1 => {
                let want = unit.plain(t);
                if let E::Id(n) = &**a {
                    let still = |t: &Ty| (t.base.clone(), t.ptr, t.dims.len());
                    if t.quals.contains("volatile") && of(n).is_some_and(|o| !o.quals.contains("volatile") && still(&o) == still(&want)) {
                        return (**a).clone();
                    }
                }
                let E::Bin("+", x, y) = &**a else { return e };
                for (x, y) in [(x, y), (y, x)] {
                    let (E::Bin("*", i, k), E::Cast(c, g)) = (&**x, &**y) else { continue };
                    let (E::Num(k, _), E::Id(n)) = (&**k, &**g) else { continue };
                    let Some(own) = of(n) else { continue };
                    let element = own.base == want.base && own.ptr + own.dims.len() == 1;
                    let size = unit.size(&Ty { ptr: 0, dims: vec![], ..want.clone() });
                    if element && size == Some(*k) && (c.ptr > 0 || matches!(c.base.as_str(), "s32" | "u32")) {
                        return E::Un("&", Box::new(E::Index(g.clone(), i.clone())));
                    }
                }
                e
            }
            _ => e,
        }
    }
    map_body(body, &mut |e| go(e, unit, &of));
}

/// The local an expression steps by a constant.
fn stepped(e: &E) -> Option<&str> {
    match e {
        E::Post("++" | "--", a) | E::Un("++" | "--", a) => match &**a {
            E::Id(n) => Some(n),
            _ => None,
        },
        E::Asg("+=" | "-=", a, b) if matches!(**b, E::Num(..)) => match &**a {
            E::Id(n) => Some(n),
            _ => None,
        },
        E::Asg("=", a, b) => match (&**a, &**b) {
            (E::Id(n), E::Bin("+", x, y)) if matches!(&**x, E::Id(m) if m == n) && matches!(**y, E::Num(..)) => Some(n),
            _ => None,
        },
        _ => None,
    }
}

fn mentions(e: &E, name: &str) -> bool {
    let mut hit = false;
    walk(e, &mut |x| hit |= matches!(x, E::Id(n) if n == name));
    hit
}

fn value_of(s: &S, name: &str) -> Option<E> {
    match s {
        S::Expr(E::Asg("=", a, b)) if matches!(&**a, E::Id(n) if n == name) && matches!(**b, E::Num(..)) => Some((**b).clone()),
        _ => None,
    }
}

fn number(e: &E) -> Option<i64> {
    if let E::Num(v, _) = e { Some(*v) } else { None }
}

/// The guarded `do` loops of a list as counted loops; whether there was one.
fn counted(list: &mut Vec<S>, how: Spelling) -> bool {
    let mut any = false;
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            any |= counted(b, how);
        }
    }
    let mut k = 0;
    while k < list.len() {
        if let Some((from, made)) = loop_at(list, k, how) {
            let len = made.len();
            list.splice(from..=k, made);
            k = from + len;
            any = true;
        } else {
            k += 1;
        }
    }
    any
}

/// The loop a guarded `do` at `k` is, with the place it starts from.
fn loop_at(list: &[S], k: usize, how: Spelling) -> Option<(usize, Vec<S>)> {
    let S::If(guard, then, other) = &list[k] else { return None };
    let (Some(S::Do(inner, test)), true) = (then.last(), other.is_empty()) else { return None };
    let mut inner = inner.clone();
    let (op, left, bound) = less(test)?;
    // the counter's step: in the test, or among the steps that end the body
    let mut steps: Vec<E> = vec![];
    let counter = match &left {
        E::Un("++", a) => match &**a {
            E::Id(n) => n.clone(),
            _ => return None,
        },
        E::Id(n) => n.clone(),
        _ => return None,
    };
    while let Some(S::Expr(e)) = inner.last() {
        let Some(n) = stepped(e) else { break };
        if steps.iter().any(|s| stepped(s) == Some(n)) {
            break;
        }
        steps.insert(0, e.clone());
        inner.pop();
    }
    let in_tail = steps.iter().any(|e| stepped(e) == Some(counter.as_str()));
    if matches!(left, E::Un(..)) {
        if in_tail {
            return None;
        }
        steps.push(E::Post("++", Box::new(E::Id(counter.clone()))));
    } else if !in_tail {
        return None;
    }
    if leaves(&inner, true) || mentions(&bound, &counter) {
        return None;
    }
    // the counter's start, in the guarded block or right above
    let lead = then.iter().take_while(|s| matches!(s, S::Decl(_))).count();
    let mut before = then[lead..then.len() - 1].to_vec();
    let quiet = |s: &S| matches!(s, S::Expr(E::Asg("=", a, b)) if matches!(**a, E::Id(_)) && pure(b));
    if !before.iter().all(quiet) {
        return None;
    }
    let mut from = k;
    let mut above: Vec<S> = vec![];
    let start = if let Some(at) = before.iter().position(|s| value_of(s, &counter).is_some()) {
        let S::Expr(e) = before.remove(at) else { unreachable!() };
        e
    } else {
        // the last statement above that mentions the counter is its start, alone or in its declaration
        let at = (0..k).rev().find(|&j| {
            let mut hit = matches!(&list[j], S::Decl(v) if v.iter().any(|v| v.name == counter));
            each_expr(&list[j..=j], &mut |e| hit |= matches!(e, E::Id(n) if *n == counter));
            hit
        })?;
        if list[at + 1..k].iter().any(|s| matches!(s, S::Label(_) | S::Case(_) | S::Default)) {
            return None;
        }
        from = at;
        let e = match &list[at] {
            S::Decl(vars) => {
                let mut vars = vars.clone();
                let own = vars.iter_mut().find(|v| v.name == counter)?;
                let first = own.init.take().filter(|e| matches!(e, E::Num(..)))?;
                above.push(S::Decl(vars));
                E::Asg("=", Box::new(E::Id(counter.clone())), Box::new(first))
            }
            s => {
                value_of(s, &counter)?;
                let S::Expr(e) = s.clone() else { unreachable!() };
                e
            }
        };
        above.extend_from_slice(&list[at + 1..k]);
        e
    };
    let E::Asg(_, _, first) = &start else { unreachable!() };
    // the guard is the test before the first pass
    let (first_op, low, high) = less(guard)?;
    let begins = matches!(&low, E::Id(n) if *n == counter && from < k) || number(&low).is_some() && number(&low) == number(first);
    if !begins || first_op != op || high != bound || before.iter().any(|s| {
        let S::Expr(E::Asg(_, a, b)) = s else { return true };
        matches!(&**a, E::Id(n) if mentions(&bound, n)) || mentions(b, &counter)
    }) {
        return None;
    }
    let test = E::Bin(op, Box::new(E::Id(counter.clone())), Box::new(bound));
    let mut made = above;
    made.extend(before);
    match how {
        Spelling::Left => return None,
        Spelling::While => {
            made.push(S::Expr(start));
            inner.extend(steps.into_iter().map(S::Expr));
            made.push(S::While(test, inner));
        }
        Spelling::Counter => {
            let mut own = None;
            for e in steps {
                if stepped(&e) == Some(counter.as_str()) { own = Some(e) } else { inner.push(S::Expr(e)) }
            }
            made.push(S::For(Some(start), Some(test), own, inner));
        }
        Spelling::Header => {
            let all = steps.into_iter().reduce(|a, b| E::Comma(Box::new(a), Box::new(b)));
            made.push(S::For(Some(start), Some(test), all, inner));
        }
    }
    if lead > 0 {
        let mut block = then[..lead].to_vec();
        block.extend(made);
        made = vec![S::Block(block)];
    }
    Some((from, made))
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let word = |w: &str| source.windows(w.len()).any(|x| x.iter().copied().eq(w.chars()));
    let loops = word("do") || word("goto");
    if !loops && !word("++") && !word("+= 1") {
        return vec![];
    }
    let name: String = name.iter().collect();
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut raw = false;
    each(&func.body, &mut |s| raw |= matches!(s, S::Raw(_)));
    if raw {
        return vec![];
    }
    let mut open = func.body.clone();
    if !dead_counters(&mut open) && !loops {
        return vec![];
    }
    opened(&mut open);
    let jumps = gotos(&open);
    backward(&mut open, &jumps);
    opened(&mut open);
    own_step(&mut open);
    let mut held = open.clone();
    as_global(&mut held, &unit, &func.params, false);
    in_place(&mut held, &unit, &func.params);
    opened(&mut held);
    let mut deep = held.clone();
    as_global(&mut deep, &unit, &func.params, true);
    elements(&mut deep, &unit, &func.params);
    let mut kids: Vec<Vec<S>> = vec![];
    let mut add = |body: Vec<S>| {
        if body != func.body && !kids.contains(&body) {
            kids.push(body);
        }
    };
    let mut any = false;
    for from in [&held, &deep] {
        for how in [Spelling::Counter, Spelling::While, Spelling::Header] {
            let mut body = from.clone();
            sunk(&mut body);
            if counted(&mut body, how) {
                any = true;
                add(body);
            }
        }
    }
    let mut body = open.clone();
    if counted(&mut body, Spelling::Counter) {
        add(body);
    }
    if held != open || any || !loops {
        add(held.clone());
    }
    add(deep);
    kids.into_iter().map(|b| (cs(FAMILY), rewritten(source, &unit, &func, &b))).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "scaffolded_loops_plain.variants" {
        return None;
    }
    if a.len() < 2 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a.get(2).copied().unwrap_or("")));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[]).into_iter().map(|v| v.1.iter().collect()).collect()
    }

    const LIFT: &str = "typedef struct { f32 x; s32 n; } R;\nextern R G;\nextern s32 N;\nvoid f(R *p) {\n    if (N > 0) {\n        s32 i;\n        f32 top;\n        R *g;\n\n        i = 0;\n        top = 8.0f;\n        g = &G;\n        do {\n            do { if (p->x < top) g->n++; } while (0);\n            { long long phantom = i; }\n            h(p);\n            p++;\n        } while (++i < N);\n    }\n}\n";

    #[test]
    fn everything_off_at_once() {
        let out = all(LIFT);
        assert!(out[0].contains("        s32 i;\n        for (i = 0; i < N; i++) {\n            if (p->x < 8.0f) {\n                G.n++;\n            }\n            h(p);\n            p++;\n        }"), "{}", out[0]);
        assert!(!out[0].contains("phantom") && !out[0].contains("top") && !out[0].contains("R *g;"));
        assert!(out[1].contains("i = 0;\n        while (i < N) {") && out[1].contains("p++;\n            i++;\n        }"), "{}", out[1]);
        assert!(out[2].contains("for (i = 0; i < N; p++, i++)"), "{}", out[2]);
        assert!(out[3].contains("top = 8.0f;") && out[3].contains("for (i = 0;"), "{}", out[3]);
    }

    #[test]
    fn a_loop_whose_guard_is_another_test_stays() {
        assert!(all(&LIFT.replace("if (N > 0)", "if (N > 1)")).iter().all(|t| !t.contains("for (")));
        assert!(all(&LIFT.replace("h(p);", "if (p->n) continue;").replace("++i < N", "i < N").replace("p++;", "i++;")).iter().all(|t| !t.contains("for (")));
    }

    #[test]
    fn a_local_set_twice_keeps_its_place() {
        let out = all(&LIFT.replace("h(p);", "top = p->x;"));
        assert!(out[0].contains("p->x < top") && out[0].contains("G.n++"), "{}", out[0]);
    }

    #[test]
    fn a_local_set_inside_an_expression_is_its_value() {
        let source = "extern char T[];\nvoid f(s32 a, s32 b) {\n    char *base;\n\n    if (g(a + (base = T))) {\n        do { g(b + base); } while (0);\n    }\n}\n";
        let out = all(source);
        assert!(out.iter().any(|t| t.contains("g(a + T)") && t.contains("g(b + T)")), "{out:?}");
        assert!(out.iter().all(|t| !t.contains("T = T")));
    }

    #[test]
    fn counters_nothing_reads_go_with_the_literals() {
        let source = "void f(s32 a) {\n    u8 dead_0 = 0;\n    s32 n = 0;\n    f32 one = 1.0f;\n\n    g(one);\n    if (a) {\n        h(a);\n    } else {\n        dead_0++;\n    }\n    n++;\n    g(one, n);\n}\n";
        let out = all(source);
        assert!(out.iter().any(|t| !t.contains("dead_0") && !t.contains("one") && t.contains("g(1.0f, n);") && t.contains("n++;")), "{out:?}");
        // no loop, no one-shot loop and no such counter: nothing to take off
        assert!(all("void f(s32 a) {\n    s32 n = 0;\n\n    n++;\n    g(a, n);\n}\n").is_empty());
    }

    #[test]
    fn a_goto_back_to_its_label_is_a_loop() {
        let source = "extern s32 N;\nvoid f(s32 *p) {\n    s32 i;\n\n    i = 0;\n    if (i < N) {\nagain:\n        p[i] = 0;\n        i++;\n        if (i < N) {\n            goto again;\n        }\n    }\n}\n";
        let out = all(source);
        assert!(out[0].contains("    for (i = 0; i < N; i++) {\n        p[i] = 0;\n    }"), "{}", out[0]);
    }

    #[test]
    fn a_start_in_the_declaration_and_a_reloaded_global() {
        let source = "typedef struct { s32 a; s32 b; s32 n; } L;\nextern L *G;\nvoid f(s32 *z) {\n    L *p;\n    s32 i = 0;\n\n    g();\n    if (G->n > 0) {\n        do {\n            p = G;\n            z[0] = p->a;\n            p = G;\n            z[1] = p->b;\n            z++;\n            i++;\n        } while (i < G->n);\n    }\n}\n";
        let out = all(source);
        assert!(out[0].contains("    s32 i;\n") && out[0].contains("    g();\n    for (i = 0; i < G->n; i++) {\n        z[0] = G->a;\n        z[1] = G->b;\n        z++;\n    }"), "{}", out[0]);
        assert!(all(&source.replace("g();", "i += h();")).iter().all(|t| !t.contains("for (")));
    }

    #[test]
    fn a_goto_loop_over_integer_addresses() {
        let source = "typedef struct { s32 id; f32 x; } V;\ntypedef struct { u16 *list; u16 n; } S;\nextern V *T;\nextern S *G;\nvoid f(void) {\n    V *base;\n    V *v;\n    S *s;\n    u16 *p;\n    s16 i;\n    s16 next;\n    s16 zero;\n\n    p = G->list;\n    do { i = 0; } while (0);\n    if (p != 0) {\n        zero = 0;\n        if (((s32) G->n) >= zero) {\n            base = T;\n            do { s = G; } while (0);\nagain:\n            {\n                v = (V *) ((s16) *(volatile u16 *) p * 8);\n                v = (V *) ((char *) v + (s32) base);\n                g(v, s->n);\n                p += 1;\n                next = i + 1;\n                i = (int) next;\n            }\n            if ((s32) next <= (s32) (s = G)->n) {\n                goto again;\n            }\n        }\n    }\n}\n";
        let out = all(source);
        assert!(out.iter().any(|t| t.contains("for (i = 0; i <= G->n; i++) {\n            v = &T[(s16) *p];\n            g(v, G->n);\n            p += 1;\n        }")), "{}", out.join("\n=====\n"));
    }
}
