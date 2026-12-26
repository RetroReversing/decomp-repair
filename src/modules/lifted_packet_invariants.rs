//! Rust-only repair: a display-list loop with its lifted invariants written back at the packets.
//!
//! IDO's uopt lifts what a loop doesn't change, and m2c shows it: `if (n > 0) { a = w - 1; b = ((a * 4) & 0xFFF) << 12; .. do {
//! packets of a and b; k = (i + 1) & 0xFFFF; i = k; } while (k < n); }`, and the same again for the rows left over. The source
//! wrote every value in its packet, with `for (i = 0; i < n; i++)` on a `u16`, and kept in locals only what it converted once:
//! `size = w * h;`, `dsdx = 1024.0f / sx;`. Writing any one of them back scores worse than the draft, so one child does all:
//! 1. a local whose every read is reached by one pure value is written at the reads, and a value that a kept local holds is it;
//! 2. the guarded `do` with a counter kept twice is the `for`;
//! 3. a `u16` conversion of a product or a float is a `u16` local, above the loop when the loop reads it;
//! 4. the packets' words are spelled as the SDK's macros are: fields masked, `<< 2`, a tile's field 0 written, one line a macro.
//!
//! A rule's sites are independent texts; which definition reaches which read, over loops and arms, is an analysis.
use super::c_tree::*;
use super::draft_tree::register;
use super::loop_tree::*;
use super::loop_types::*;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "lifted_packet_invariants",
    families: &["lifted_packet_invariants"],
    needs: &["source", "name", "header"],
    order: 193,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;
type Names = BTreeSet<String>;

fn assigned(b: &[S]) -> Names {
    let mut out = Names::new();
    each_expr(b, &mut |e| if let E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) = e { if let E::Id(n) = &**a { out.insert(n.clone()); } });
    out
}

/// `{ Words *_g = cursor++; _g->w0 = A; _g->w1 = B; }`
fn packet(s: &S) -> bool {
    match s {
        S::Block(b) => matches!(&b[..], [S::Decl(v), S::Expr(E::Asg("=", a, _)), S::Expr(E::Asg("=", c, _))]
            if v.len() == 1 && matches!(v[0].init, Some(E::Post("++", _))) && matches!(&**a, E::Mem(..)) && matches!(&**c, E::Mem(..))),
        _ => false,
    }
}

fn half(e: E) -> E {
    match e {
        E::Cast(t, x) if t == Ty::of("u16") => match *x {
            E::Cast(t, x) if t == Ty::of("u16") => half(E::Cast(t, x)),
            x => cast(Ty::of("u16"), x),
        },
        x => cast(Ty::of("u16"), x),
    }
}

/// Every spelling of a value brought to one: `x & 0xFFFF` is `(u16) x`, and a widening of an unsigned short is the short.
fn plain(e: E, cx: &Cx) -> E {
    let e = map_kids(e, &mut |k| plain(k, cx));
    let small = |e: &E| cx.ty(e).map_or(false, |t| t == Ty::of("u16") || t == Ty::of("u8"));
    match e {
        E::Bin("&", x, m) if matches!(*m, E::Num(0xFFFF, _)) => half(*x),
        E::Cast(t, x) if t == Ty::of("u16") => match cx.ty(&x) {
            Some(own) if own == t => *x,
            _ => half(*x),
        },
        E::Cast(t, x) if t == Ty::of("s32") && small(&x) => *x,
        E::Cast(t, x) if t == Ty::of("f32") => match *x {
            E::Cast(u, y) if u == Ty::of("u32") && small(&y) => cast(t, *y),
            x => cast(t, x),
        },
        E::Cast(t, x) if t == Ty::of("u32") => match *x {
            // (u32) (w * 2) of a short: w * 2U
            E::Bin("*", a, k) if small(&a) && matches!(*k, E::Num(0..=0xFFFF, _)) => match *k {
                E::Num(v, _) => E::Bin("*", a, Box::new(E::Num(v, format!("{v}U")))),
                k => bin("*", *a, k),
            },
            x => cast(t, x),
        },
        // (f32) w * x: the product converts it
        E::Bin(op @ ("*" | "/"), a, b) => {
            let bare = |x: E, other: &E| match x {
                E::Cast(t, y) if t == Ty::of("f32") && small(&y) && cx.ty(other).map_or(false, |t| t == Ty::of("f32")) => *y,
                x => x,
            };
            let a = bare(*a, &b);
            let b = if matches!(a, E::Cast(..)) { bare(*b, &a) } else { *b };
            bin(op, a, b)
        }
        E::Cast(t, x) if t == Ty::of("s32") && cx.ty(&x).map_or(false, |own| own == t) => *x,
        e => e,
    }
}

struct Fold<'a> {
    cx: &'a Cx,
    keep: Names,
    /// What each folded local holds, and what each kept one does.
    env: BTreeMap<String, E>,
    held: Vec<(E, String)>,
    conversions: Vec<E>,
    missed: bool,
}

impl Fold<'_> {
    fn read(&mut self, e: E) -> E {
        let e = self.with(e);
        let e = plain(e, self.cx);
        self.as_held(e)
    }

    fn with(&mut self, e: E) -> E {
        match e {
            E::Asg(op, a, v) => {
                let a = if let E::Id(_) = *a { *a } else { self.with(*a) };
                E::Asg(op, Box::new(a), Box::new(self.with(*v)))
            }
            E::Id(n) => match self.env.get(&n) {
                Some(v) => v.clone(),
                None => {
                    if self.cx.is_local(&n) && !self.cx.func_params.contains(&n) && !self.keep.contains(&n) {
                        self.keep.insert(n.clone());
                        self.missed = true;
                    }
                    id(&n)
                }
            },
            e => map_kids(e, &mut |k| self.with(k)),
        }
    }

    fn as_held(&self, e: E) -> E {
        if let E::Asg(op, a, v) = e {
            return E::Asg(op, a, Box::new(self.as_held(*v)));
        }
        let e = map_kids(e, &mut |k| self.as_held(k));
        self.held.iter().find(|h| h.0 == e).map(|h| id(&h.1)).unwrap_or(e)
    }

    fn forget(&mut self, names: &Names) {
        let gone = |e: &E| names.iter().any(|n| uses(e, n));
        self.env.retain(|n, v| !names.contains(n) && !gone(v));
        self.held.retain(|(v, n)| !names.contains(n) && !gone(v));
    }

    fn convert(&mut self, e: &E) {
        kids(e).into_iter().for_each(|k| self.convert(k));
        if let E::Cast(t, x) = e {
            let made = matches!(&**x, E::Bin("*" | "/", a, b) if !matches!(**a, E::Num(..)) && !matches!(**b, E::Num(..)) || self.cx.ty(x).map_or(false, |t| t.is_float()));
            if *t == Ty::of("u16") && made && !self.conversions.contains(e) {
                self.conversions.push(e.clone());
            }
        }
    }

    fn body(&mut self, b: Vec<S>) -> Vec<S> {
        let mut out = vec![];
        for s in b {
            match s {
                S::Expr(E::Asg("=", a, v)) if matches!(&*a, E::Id(n) if self.cx.is_local(n)) => {
                    let n = show(&a);
                    let mut v = self.read(*v);
                    let ty = self.cx.vars.get(&n).cloned().unwrap_or(Ty::of("s32"));
                    // what the local's own type makes of it
                    if ty == Ty::of("u16") && self.cx.ty(&v).map_or(true, |t| t != ty) && !matches!(v, E::Num(0..=0xFFFF, _)) {
                        v = half(v);
                    }
                    self.forget(&[n.clone()].into());
                    let still = pure(&v) && !self.cx.loads(&v) && !uses(&v, &n);
                    self.convert(&v);
                    if self.keep.contains(&n) || !still {
                        self.keep.insert(n.clone());
                        if still && !matches!(v, E::Num(..) | E::Id(_)) {
                            self.held.push((v.clone(), n.clone()));
                        }
                        out.push(S::Expr(E::Asg("=", a, Box::new(v))));
                    } else {
                        self.env.insert(n, v);
                    }
                }
                S::Expr(e) => {
                    let e = self.read(e);
                    self.convert(&e);
                    let set = assigned(&[S::Expr(e.clone())]);
                    self.forget(&set);
                    out.push(S::Expr(e));
                }
                S::Block(b) => {
                    let b: Vec<S> = b.into_iter().map(|s| match s {
                        S::Expr(E::Asg(op, a, v)) => {
                            let v = self.read(*v);
                            self.convert(&v);
                            S::Expr(E::Asg(op, a, Box::new(v)))
                        }
                        s => s,
                    }).collect();
                    // the packet's own step of the cursor
                    let mut moved = Names::new();
                    b.iter().for_each(|s| own(s).into_iter().for_each(|e| walk(e, &mut |e| if let E::Post(_, a) = e { moved.insert(show(a)); })));
                    self.forget(&moved);
                    out.push(S::Block(b));
                }
                S::If(c, x, y) => {
                    let c = self.read(c);
                    // a value written into a kept local's test is that local's
                    let set: Names = assigned(&x).union(&assigned(&y)).cloned().collect();
                    let at = (self.env.clone(), self.held.clone());
                    let x = self.body(x);
                    (self.env, self.held) = at.clone();
                    let y = self.body(y);
                    (self.env, self.held) = at;
                    self.forget(&set);
                    out.push(S::If(c, x, y));
                }
                S::Do(b, c) => {
                    let set = assigned(&b);
                    self.forget(&set);
                    let b = self.body(b);
                    let c = self.read(c);
                    self.forget(&set);
                    out.push(S::Do(b, c));
                }
                S::Return(e) => out.push(S::Return(e.map(|e| self.read(e)))),
                s => out.push(s),
            }
        }
        out
    }
}

/// `k = 0; i = 0; do { .. k = (i + 1) & 0xFFFF; i = k; } while (k < n);`: k is i. Returns what was k.
fn one_counter(b: &mut Vec<S>, cx: &Cx, any: &mut Vec<(String, String)>) {
    for s in b.iter() {
        if let S::Do(x, _) = s {
            if let [.., S::Expr(E::Asg("=", k, v)), S::Expr(E::Asg("=", i, w))] = &x[..] {
                let (E::Id(k), E::Id(i)) = (&**k, &**i) else { continue };
                let up = matches!(&**v, E::Bin("&", s, m) if matches!(**m, E::Num(0xFFFF, _)) && **s == bin("+", id(i), num(1)));
                let before = assigned(&x[..x.len() - 2]);
                if up && **w == id(k) && cx.is_local(k) && cx.is_local(i) && !before.contains(k) && !before.contains(i) {
                    any.push((k.clone(), i.clone()));
                }
            }
        }
    }
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| one_counter(x, cx, any)));
}

fn zero_sets(b: &[S], n: &str) -> (usize, usize) {
    let (mut zero, mut all) = (0, 0);
    each_expr(b, &mut |e| if let E::Asg(_, a, v) = e { if **a == id(n) { all += 1; zero += matches!(**v, E::Num(0, _)) as usize; } });
    (zero, all)
}

fn drop_where(b: &mut Vec<S>, f: &dyn Fn(&S) -> bool) {
    b.retain(|s| !f(s));
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| drop_where(x, f)));
}

/// `if (n > 0) { do { .. i = (u16) (i + 1); } while (i < n); }` below `i = 0;` is the `for`.
fn counted(b: &mut Vec<S>, i: &str, made: &mut bool) {
    let mut k = 0;
    while k < b.len() {
        let whole = match &b[k] {
            S::If(c, x, y) if y.is_empty() => match (&x[..], c) {
                ([S::Do(l, t)], E::Bin(">", n, z)) if matches!(**z, E::Num(0, _)) && *t == bin("<", id(i), (**n).clone()) => match l.last() {
                    Some(S::Expr(E::Asg("=", a, v))) if **a == id(i) && **v == cast(Ty::of("u16"), bin("+", id(i), num(1))) => Some((l[..l.len() - 1].to_vec(), t.clone())),
                    _ => None,
                },
                _ => None,
            },
            _ => None,
        };
        if let Some((l, t)) = whole {
            let start = b[..k].iter().rposition(|s| matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(i) && matches!(**v, E::Num(0, _))));
            if let Some(at) = start.filter(|at| !b[at + 1..k].iter().any(|s| holds(s, &id(i)))) {
                let set = E::Asg("=", Box::new(id(i)), Box::new(num(0)));
                b[k] = S::For(Some(set), Some(t), Some(E::Post("++", Box::new(id(i)))), l);
                b.remove(at);
                *made = true;
                return;
            }
        }
        bodies_mut(&mut b[k]).into_iter().for_each(|x| counted(x, i, made));
        k += 1;
    }
}

/// The fields of one word, as `(v & mask) << by` or a constant.
fn fields(e: &E, out: &mut Vec<E>) {
    match e {
        E::Bin("|", a, b) => {
            fields(a, out);
            fields(b, out);
        }
        E::Cast(t, x) if (*t == Ty::of("s32") || *t == Ty::of("u32")) && matches!(**x, E::Bin("|", ..)) => fields(x, out),
        e => out.push(e.clone()),
    }
}

/// `x * 4` in a field is the macros' `<< 2`.
fn quarter(e: E) -> E {
    match map_kids(e, &mut quarter) {
        E::Bin("*", x, k) if matches!(*k, E::Num(4, _)) => E::Bin("<<", x, Box::new(num(2))),
        e => e,
    }
}

fn word(e: E, cx: &Cx) -> E {
    let mut all = vec![];
    fields(&e, &mut all);
    if all.len() < 2 {
        return match e {
            // (void *) ((i * size * 2) + (u8 *) image): the image's own elements
            E::Cast(t, x) if t.ptr == 1 => match *x {
                E::Bin("+", n, p) => match (*n, *p) {
                    (E::Bin("*", n, k), E::Cast(b, p)) if matches!(*k, E::Num(2, _)) && b == Ty::to("u8") => bin("+", *n, cast(Ty::to("u16"), *p)),
                    (n, p) => cast(t, bin("+", n, p)),
                },
                x => cast(t, x),
            },
            E::Cast(t, x) if t == Ty::of("u32") => cast(t, word(*x, cx)),
            e => e,
        };
    }
    let mask = |e: E| match cx.ty(&e) {
        Some(t) if t == Ty::of("u8") => bin("&", e, num(0xFF)),
        Some(t) if t == Ty::of("u16") => bin("&", e, E::Num(0xFFFF, "0xFFFF".into())),
        _ => e,
    };
    // the macros write a word from its top field down
    fn top(e: &E) -> i64 {
        match e {
            E::Num(v, _) => v & 0xFFFFFFFF,
            E::Bin("<<", x, k) => top(x) << if let E::Num(k @ 0..=31, _) = **k { k } else { 0 },
            E::Bin("&", _, m) => top(m),
            _ => 0,
        }
    }
    all = all.into_iter().map(|e| match quarter(e) {
        E::Bin("<<", x, k) => E::Bin("<<", Box::new(mask(*x)), k),
        E::Num(v, t) => E::Num(v, t),
        e => mask(e),
    }).collect();
    all.sort_by_key(|e| -top(e));
    // a rectangle in tile 0
    if matches!(&all[0], E::Bin("<<", x, k) if matches!(**k, E::Num(12, _)) && matches!(&**x, E::Bin("&", _, m) if matches!(**m, E::Num(0xFFF, _)))) {
        all.insert(0, num(0));
    }
    let first = all.remove(0);
    all.into_iter().fold(first, |a, b| bin("|", a, b))
}

fn spelled(b: &mut Vec<S>, cx: &Cx) {
    for s in b.iter_mut() {
        if packet(s) {
            if let S::Block(x) = s {
                for s in x.iter_mut() {
                    if let S::Expr(E::Asg(_, _, v)) = s {
                        **v = word(std::mem::replace(&mut **v, num(0)), cx);
                    }
                }
            }
        } else {
            bodies_mut(s).into_iter().for_each(|x| spelled(x, cx));
        }
    }
}

/// Prints the body, the packets of one macro on one line.
fn lay(b: &[S], indent: usize, out: &mut String) {
    let pad = "    ".repeat(indent);
    let call = |s: &S| {
        let mut any = false;
        each_expr(std::slice::from_ref(s), &mut |e| any |= matches!(e, E::Call(..)));
        any
    };
    let mut k = 0;
    while k < b.len() {
        if packet(&b[k]) {
            let run = if call(&b[k]) { 1 } else { b[k..].iter().take_while(|s| packet(s) && !call(s)).count() };
            let lines: Vec<String> = b[k..k + run].iter().map(|s| {
                let mut t = String::new();
                print(std::slice::from_ref(s), 0, &mut t);
                t.split_whitespace().collect::<Vec<_>>().join(" ")
            }).collect();
            let between = if run > 2 { " ".to_string() } else { format!("\n{pad}") };
            *out += &format!("{pad}{}\n", lines.join(&between));
            k += run;
            continue;
        }
        match &b[k] {
            S::If(c, x, y) if !x.is_empty() => {
                *out += &format!("{pad}if ({}) {{\n", show(c));
                lay(x, indent + 1, out);
                if !y.is_empty() {
                    *out += &format!("{pad}}} else {{\n");
                    lay(y, indent + 1, out);
                }
                *out += &format!("{pad}}}\n");
            }
            S::For(Some(a), Some(c), Some(n), x) => {
                *out += &format!("{pad}for ({}; {}; {}) {{\n", show(a), show(c), show(n));
                lay(x, indent + 1, out);
                *out += &format!("{pad}}}\n");
            }
            s => print(std::slice::from_ref(s), indent, out),
        }
        k += 1;
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let text: String = source.iter().collect();
    if !text.contains("++;") || !text.contains("while (") {
        return vec![];
    }
    let Some((unit, func)) = read(source, header, &name) else { return vec![] };
    let mut body = func.body.clone();
    let mut packets = 0;
    each(&body, &mut |s| packets += packet(s) as usize);
    let mut locals: Vec<Var> = vec![];
    for s in &body {
        if let S::Decl(v) = s {
            locals.extend(v.iter().cloned());
        }
    }
    // the walk below follows these statements and no other, and nothing may write a local through its address
    let mut other = false;
    each(&body, &mut |s| {
        other |= match s {
            S::Block(_) => !packet(s),
            S::Do(b, _) => b.iter().any(|s| matches!(s, S::If(..) | S::Do(..) | S::Return(_))),
            S::Expr(_) | S::Decl(_) | S::If(..) | S::Return(_) => false,
            _ => true,
        }
    });
    each_expr(&body, &mut |e| other |= matches!(e, E::Un("&", a) if matches!(**a, E::Id(_))));
    if other || packets < 4 || locals.iter().any(|v| v.init.is_some() || v.storage == "static") {
        return vec![];
    }
    body.retain(|s| !matches!(s, S::Decl(_)));
    let mut vars: BTreeMap<String, Ty> = func.params.iter().map(|p| (p.name.clone(), p.ty.clone())).collect();
    vars.extend(locals.iter().map(|v| (v.name.clone(), v.ty.clone())));
    let mut cx = Cx { unit, vars, func_params: func.params.iter().map(|p| p.name.clone()).collect(), little: false };

    // 2, first half: one counter, a u16
    let mut pairs = vec![];
    one_counter(&mut body, &cx, &mut pairs);
    let [(k, i)] = &pairs[..] else { return vec![] };
    let ((zk, ak), (zi, ai)) = (zero_sets(&body, k), zero_sets(&body, i));
    if zk != 1 || zi != 1 || ak != 2 || ai != 2 {
        return vec![];
    }
    let (k, i) = (k.clone(), i.clone());
    drop_where(&mut body, &|s| matches!(s, S::Expr(E::Asg("=", a, v)) if (**a == id(&k) && matches!(**v, E::Num(0, _))) || (**a == id(&i) && **v == id(&k))));
    map_body(&mut body, &mut |e| subst(e, &k, &id(&i)));
    cx.vars.insert(i.clone(), Ty::of("u16"));

    // `a = b;` as the only definition of a, b read no more: b is a
    for _ in 0..4 {
        let mut found = None;
        for (at, s) in body.iter().enumerate() {
            if let S::Expr(E::Asg("=", a, b)) = s {
                if let (E::Id(a), E::Id(b)) = (&**a, &**b) {
                    let mut later = false;
                    each_expr(&body[at + 1..], &mut |e| later |= *e == id(b));
                    let mut before = false;
                    each_expr(&body[..at], &mut |e| before |= *e == id(a));
                    let local = |n: &str| cx.is_local(n) && !cx.func_params.iter().any(|p| p == n);
                    if local(a) && local(b) && !later && !before && cx.vars.get(a) == cx.vars.get(b) {
                        found = Some((at, a.clone(), b.clone()));
                        break;
                    }
                }
            }
        }
        let Some((at, a, b)) = found else { break };
        body.remove(at);
        map_body(&mut body, &mut |e| subst(e, &b, &id(&a)));
    }

    // a local given only shorts is a short
    let words: Vec<String> = locals.iter().filter(|v| v.ty == Ty::of("s32") || v.ty == Ty::of("u32")).map(|v| v.name.clone()).collect();
    for n in words {
        let (mut all, mut short, mut taken) = (0, 0, false);
        each_expr(&body, &mut |e| match e {
            E::Asg("=", a, v) if **a == id(&n) => {
                all += 1;
                short += (matches!(**v, E::Num(0..=0xFFFF, _)) || matches!(&**v, E::Bin("&", _, m) if matches!(**m, E::Num(0xFFFF, _))) || cx.ty(v).map_or(false, |t| t == Ty::of("u16") || t == Ty::of("u8"))) as usize;
            }
            E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(&n) => taken = true,
            _ => {}
        });
        if all > 1 && all == short && !taken {
            cx.vars.insert(n, Ty::of("u16"));
        }
    }

    // 1: what one value reaches
    let mut keep: Names = [i.clone()].into();
    let mut made = None;
    for _ in 0..locals.len() + 1 {
        let mut f = Fold { cx: &cx, keep: keep.clone(), env: BTreeMap::new(), held: vec![], conversions: vec![], missed: false };
        let b = f.body(body.clone());
        let done = !f.missed;
        keep = f.keep;
        if done {
            made = Some((b, f.conversions));
            break;
        }
    }
    let Some((mut body, conversions)) = made else { return vec![] };

    // 2: the for
    let mut looped = false;
    counted(&mut body, &i, &mut looped);
    let Some(at) = body.iter().position(|s| matches!(s, S::For(..))).filter(|_| looped) else { return vec![] };

    // 3: conversions as locals
    let within = assigned(&body[at..=at]);
    let mut taken: Names = cx.vars.keys().chain(cx.unit.globals.keys()).chain(cx.unit.given.keys()).cloned().collect();
    let (mut above, mut below) = (vec![], vec![]);
    let mut at = at;
    for c in conversions {
        let c = above.iter().chain(&below).fold(c, |c, (n, v): &(String, E)| replace(c, v, &id(n)));
        if within.iter().any(|n| uses(&c, n)) {
            continue;
        }
        let Some(first) = body.iter().position(|s| holds(s, &c)).filter(|k| *k >= at) else { continue };
        let n = (0..).map(|k| format!("part{k}")).find(|n| !taken.contains(n)).unwrap();
        taken.insert(n.clone());
        cx.vars.insert(n.clone(), Ty::of("u16"));
        let bare = if let E::Cast(_, x) = &c { (**x).clone() } else { c.clone() };
        // written where it is assigned already, `y = (u16) (a * b)`, it needs no local of its own
        map_body(&mut body, &mut |e| replace(e, &c, &id(&n)));
        if first == at {
            body.insert(at, asg(id(&n), bare));
            at += 1;
            above.push((n, c));
        } else {
            // the arm that reads it, just above the first packet that does
            let inside = bodies_mut(&mut body[first]).into_iter().find(|b| b.iter().any(|s| holds(s, &id(&n))));
            match inside {
                Some(b) => {
                    let k = b.iter().position(|s| holds(s, &id(&n))).unwrap();
                    let k = b[..k].iter().rposition(|s| !packet(s)).map_or(0, |k| k + 1);
                    b.insert(k, asg(id(&n), bare));
                }
                None => body.insert(first, asg(id(&n), bare)),
            }
            below.push((n, c));
        }
    }

    // 4: the words, and what a u16 local is given needs no cast
    spelled(&mut body, &cx);
    fn bare(b: &mut Vec<S>, cx: &Cx) {
        for s in b {
            match s {
                S::Expr(E::Asg("=", a, v)) if cx.ty(a) == Some(Ty::of("u16")) => {
                    if let E::Cast(t, x) = &**v {
                        if *t == Ty::of("u16") {
                            *v = x.clone();
                        }
                    }
                    let up = match &**v {
                        E::Bin("+", x, y) if x == a => Some((**y).clone()),
                        _ => None,
                    };
                    if let Some(y) = up {
                        *s = S::Expr(E::Asg("+=", a.clone(), Box::new(y)));
                    }
                }
                S::If(c, ..) => match c {
                    // the sources of these say `if (rest)`
                    E::Bin("!=", x, z) if matches!(**z, E::Num(0, _)) && matches!(**x, E::Id(_)) => *c = (**x).clone(),
                    E::Bin(op @ ("!=" | "=="), x, y) if matches!(**x, E::Id(_)) && matches!(**y, E::Bin("*", ..)) => *c = E::Bin(op, y.clone(), x.clone()),
                    _ => {}
                },
                _ => {}
            }
            bodies_mut(s).into_iter().for_each(|x| bare(x, cx));
        }
    }
    bare(&mut body, &cx);

    // the locals: registers first, then what has a home on the stack, from the top down
    let read_now = |n: &str| {
        let mut any = false;
        each_expr(&body, &mut |e| any |= *e == id(n));
        each(&body, &mut |s| if let S::Decl(v) = s { any |= v.iter().any(|v| v.init.as_ref().map_or(false, |e| uses(e, n))); });
        any
    };
    let home = |n: &str| n.strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok());
    let (mut homes, registers): (Vec<&Var>, Vec<&Var>) = locals.iter().filter(|v| read_now(&v.name)).partition(|v| home(&v.name).is_some() && register(&v.name).is_none());
    homes.sort_by_key(|v| -home(&v.name).unwrap());
    let params = func.params.iter().map(|v| v.ty.declare(&v.name)).collect::<Vec<_>>().join(", ");
    let storage = if func.storage.is_empty() { String::new() } else { format!("{} ", func.storage) };
    let mut text = format!("{storage}{}({params}) {{\n", func.ret.declare(&func.name));
    let mut declare = |n: &str| text += &format!("    {};\n", cx.vars[n].declare(n));
    registers.iter().for_each(|v| declare(&v.name));
    above.iter().for_each(|v| declare(&v.0));
    homes.iter().for_each(|v| declare(&v.name));
    below.iter().for_each(|v| declare(&v.0));
    text += "\n";
    lay(&body, 1, &mut text);
    text += "}";
    let mut out = source[..func.start].to_vec();
    out.extend(text.chars());
    out.extend_from_slice(&source[func.end..]);
    vec![(cs("lifted_packet_invariants"), out)]
}

fn holds(s: &S, e: &E) -> bool {
    let mut any = false;
    each_expr(std::slice::from_ref(s), &mut |x| any |= x == e);
    any
}

fn replace(e: E, what: &E, by: &E) -> E {
    if e == *what {
        return by.clone();
    }
    map_kids(e, &mut |k| replace(k, what, by))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "lifted_packet_invariants.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HEADER: &str = "typedef unsigned char u8; typedef signed char s8; typedef unsigned short u16; typedef short s16; typedef unsigned int u32; typedef int s32; typedef float f32;";
    const TOP: &str = "typedef struct { u32 w0; u32 w1; } Words;
extern s32 kind;
void strips(Words **out, u16 wide, u16 rows, f32 scale, u16 *image) {
    Words *g;
    u16 part;
    s32 n;
    s32 a;
    s32 b;
    s32 c;
    s32 k;
    s32 i;
    f32 f;

    g = *out;
    n = rows & 0xFFFF;
    i = 0;
    if (n > 0) {
        a = wide - 1;
        b = ((a * 4) & 0xFFF) << 0xC;
        f = (f32) (u32) wide;
        c = (u16) (f * scale) & 0xFFFF;
        k = 0;
        do {
";
    const PACKETS: &str = "            { Words *_g = g++; _g->w0 = (s32) (((kind & 7) << 0x15) | 0xFD000000 | (a & 0xFFF)); _g->w1 = (u32) ((void *) ((k * c * 2) + (u8 *) image)); }
            { Words *_g = g++; _g->w0 = 0xE6000000; _g->w1 = (u32) (0); }
            { Words *_g = g++; _g->w0 = 0xF2000000; _g->w1 = (u32) (b | (a & 0xFFF)); }
            { Words *_g = g++; _g->w0 = 0xE7000000; _g->w1 = (u32) (0); }
";
    const END: &str = "            k = (i + 1) & 0xFFFF;
            i = k;
        } while (k < n);
    }
    *out = g;
}
";

    fn run(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("strips"), &cs(HEADER)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn the_loop_is_a_for_with_its_values_in_the_packets() {
        let made = run(&format!("{TOP}{PACKETS}{END}"));
        assert_eq!(made.len(), 1);
        let t = &made[0];
        assert!(t.contains("for (i = 0; i < ") && t.contains("; i++) {"), "{t}");
        assert!(t.contains("u16 part0;") && t.contains("part0 = wide * scale;\n    for ("), "{t}");
        assert!(t.contains("0xFD000000 | ((kind & 7) << 0x15) | ((wide - 1) & 0xFFF)"), "{t}");
        assert!(t.contains("i * part0 + (u16 *) image"), "{t}");
        assert!(t.contains("_g->w1 = 0 | ((((wide - 1) << 2) & 0xFFF) << 0xC) | ((wide - 1) & 0xFFF); } { Words"), "{t}");
        assert!(!t.contains("while") && !t.contains("s32 a;") && !t.contains(" k ="), "{t}");
    }

    #[test]
    fn a_value_the_loop_changes_stays_in_its_local() {
        let t = run(&format!("{TOP}{PACKETS}            a = a + 2;\n{END}"));
        assert!(t.iter().all(|t| t.contains("a += 2;") || t.contains("a = a + 2;")), "{t:?}");
        assert!(t.iter().all(|t| t.contains("(a & 0xFFF)")), "{t:?}");
    }

    #[test]
    fn a_jump_or_an_address_taken_is_left_alone() {
        assert!(run(&format!("{TOP}{PACKETS}            if (kind == 9) break;\n{END}")).is_empty());
        assert!(run(&format!("{TOP}{PACKETS}            kind = *&a;\n{END}")).is_empty());
        assert!(run(&format!("{TOP}{END}")).is_empty());
    }
}
