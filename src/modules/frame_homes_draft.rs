//! Rust-only repair: an IDO `-O1` draft with every local at its home in the target's frame, in one child.
//!
//! At `-O1` IDO gives each declared local a home on the stack, from the top of the frame down in the order of declaration, and
//! m2c names what it sees there by its offset, `sp208`. The draft also has locals the source hasn't (`temp_t7_9`, registers m2c
//! named), each of which takes a home too, and a record passed by address is a loose word for each member it saw. Then the
//! frame is too large and nearly every row differs, whatever else is put right. So all of it goes in one child:
//! 1. temporaries set once are written at their uses, and a slot a search split in two is one again;
//! 2. a cell passed by address is a record with the cells above it as members, as long as what is cleared or read through it;
//! 3. gotos and `do` loops are the loops they were, for `i++` in a `for` keeps the register that a statement of its own reloads;
//! 4. m2c's shapes for what `-O1` doesn't change go back to the source's: a `switch` that kept its value in a register, code m2c
//!    wrote twice for one jump, a constant it moved over a comparison, a global that is an array, the order of statements;
//! 5. the locals are declared by their homes, with a pad where the target's frame has room nobody names.
//!
//! `-O1` hands out registers in turn, so one load too many changes the name of every register after it: each of these alone can
//! score worse than none, and there is one child with all of them.
//!
//! No rule can say this: it takes use counts, scopes, the target's homes and calls, and one child for all of it.
use super::c_tree::*;
use super::draft_callees::listed;
use super::draft_tree::*;
use super::loop_inductions::*;
use super::loop_tree::*;
use super::loop_types::*;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "frame_homes_draft",
    families: &["frame_homes_draft"],
    needs: &["source", "name", "header", "asm"],
    order: 194,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn home(n: &str) -> Option<i64> {
    n.strip_prefix("sp").and_then(|h| i64::from_str_radix(h, 16).ok())
}

/// The size of the target's frame, from `addiu $sp, $sp, -0x220`.
fn frame(asm: &str) -> Option<i64> {
    asm.lines().find_map(|l| {
        let t = l.split("addiu").nth(1)?;
        let mut a = t.split(',').map(|x| x.trim());
        let sp = |x: Option<&str>| x.map_or(false, |x| x.trim_start_matches('$') == "sp");
        if !sp(a.next()) || !sp(a.next()) {
            return None;
        }
        let n = a.next()?.split_whitespace().next()?.strip_prefix('-')?;
        number(n)
    })
}

/// Whether the target keeps each named local in memory: `-O1` stores the first argument home and reads it back all over.
fn all_at_home(asm: &str, size: i64) -> bool {
    let at = format!("0x{:x}($sp)", size);
    let upper = format!("0x{:X}($sp)", size);
    asm.lines().filter(|l| l.contains("lw") && (l.contains(&at) || l.contains(&upper))).count() > 1
}

fn count(b: &[S], n: &str) -> (usize, usize) {
    let (mut all, mut sets) = (0, 0);
    each_expr(b, &mut |e| match e {
        E::Id(x) if x == n => all += 1,
        E::Asg(_, a, _) | E::Post(_, a) | E::Un("++" | "--" | "&", a) if **a == id(n) => sets += 1,
        _ => {}
    });
    (all, sets)
}

/// `__repair_result_sp208`, a second name a search gave a slot: the slot.
fn one_name(d: &mut Draft) {
    let twice: Vec<(String, String)> = d.locals.iter().filter_map(|v| {
        let n = v.name.strip_prefix("__repair_")?.rsplit('_').next()?;
        let same = d.locals.iter().any(|o| o.name == n && o.ty == v.ty);
        (home(n).is_some() && same).then(|| (v.name.clone(), n.to_string()))
    }).collect();
    for (a, b) in twice {
        map_body(&mut d.body, &mut |e| subst(e, &a, &id(&b)));
        d.locals.retain(|v| v.name != a);
    }
}

/// `&sp1E8 + 0xE` is m2c's 0xE bytes above the cell, whatever type the cell got.
fn cell_bytes(d: &mut Draft) {
    fn go(e: E) -> E {
        match map_kids(e, &mut go) {
            E::Bin(op @ ("+" | "-"), a, k) if matches!(&*a, E::Un("&", x) if matches!(&**x, E::Id(n) if home(n).is_some())) => bin(op, cast(Ty::to("u8"), *a), *k),
            e => e,
        }
    }
    map_body(&mut d.body, &mut go);
}

/// Casts the target does nothing for: `*(u8 *) p = (s8) x` stores the same byte without, and `(u8) sp1D8` would load the
/// word's low byte, `lbu 0x1DB($sp)`.
fn idle_casts(d: &mut Draft, asm: &str) {
    let has = |op: &str, at: i64| {
        let (a, b) = (format!("0x{at:x}($sp)"), format!("0x{at:X}($sp)"));
        asm.lines().any(|l| (l.contains(&a) || l.contains(&b)) && l.split_whitespace().any(|w| w == op))
    };
    let whole = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && !t.is_float() && t.func.is_none();
    fn go(e: E, cx: &Cx, has: &dyn Fn(&str, i64) -> bool, whole: &dyn Fn(&Ty) -> bool) -> E {
        match map_kids(e, &mut |k| go(k, cx, has, whole)) {
            E::Asg("=", a, v) => {
                let z = cx.ty(&a).filter(|t| whole(t)).and_then(|t| cx.unit.size(&t)).unwrap_or(8);
                let mut v = *v;
                while let E::Cast(t, x) = &v {
                    // (a cast of a cast that is narrower is another value)
                    let plain = cx.ty(x).map_or(false, |own| whole(&own));
                    if whole(t) && z < 4 && plain && cx.unit.size(t).map_or(false, |n| n >= z) {
                        v = (**x).clone();
                    } else {
                        break;
                    }
                }
                E::Asg("=", a, Box::new(v))
            }
            E::Cast(t, x) if whole(&t) => {
                let word = matches!(&*x, E::Id(n) if home(n).is_some()) && cx.ty(&x).map_or(false, |t| whole(&t) && cx.unit.size(&t) == Some(4));
                let at = if let E::Id(n) = &*x { home(n).unwrap_or(0) } else { 0 };
                let gone = match cx.unit.size(&t) {
                    Some(1) => !has("lbu", at + 3) && !has("lb", at + 3),
                    Some(2) => !has("lhu", at + 2) && !has("lh", at + 2),
                    _ => false,
                };
                if word && gone { *x } else { E::Cast(t, x) }
            }
            e => e,
        }
    }
    map_body(&mut d.body, &mut |e| go(e, &d.cx, &has, &whole));
}

/// `x = x + e;` and `x = f() + x;` as `x += e;`: the target then uses the sum's register on, and doesn't load x again.
fn compounds(b: &mut Vec<S>, cx: &Cx) {
    for s in b.iter_mut() {
        // `M = (u8) (M & e);`
        if let S::Expr(E::Asg("=", a, v)) = s {
            let own = cx.ty(a);
            let mut v = &**v;
            while let E::Cast(t, x) = v {
                if own.as_ref() != Some(t) { break; }
                v = x;
            }
            if let E::Bin(op @ ("&" | "|"), x, y) = v {
                let op = if *op == "&" { "&=" } else { "|=" };
                let place = |e: &E| match (cx.address(e), cx.address(a)) { (Some(p), Some(q)) => p == q, _ => e == &**a };
                // (`M = e | M` takes M's address first, `M |= e` last)
                if pure(a) && pure(v) && place(x) && !place(y) {
                    *s = S::Expr(E::Asg(op, a.clone(), y.clone()));
                }
            }
        }
        if let S::Expr(E::Asg("=", a, v)) = s {
            if let (E::Id(_), E::Bin(op @ ("+" | "-"), x, y)) = (&**a, &**v) {
                let op = if *op == "+" { "+=" } else { "-=" };
                let whole = cx.ty(a).map_or(false, |t| t.ptr == 0);
                if whole && x == a && !uses(y, &show(a)) {
                    *s = S::Expr(E::Asg(op, a.clone(), y.clone()));
                } else if whole && op == "+=" && matches!(**x, E::Call(..)) && y == a && !uses(x, &show(a)) {
                    *s = S::Expr(E::Asg(op, a.clone(), x.clone()));
                }
            }
        }
        bodies_mut(s).into_iter().for_each(|x| compounds(x, cx));
    }
}

/// `*(p + i)` on a `s32 *` that is only m2c's word for a pointer it knew nothing of, with i a counter that goes up by one:
/// bytes, for no loop reads a word at every address. And `p[0xB] = x` where the target stores a byte at 0xB and nothing at 0x2C.
fn byte_reads(d: &mut Draft, asm: &str) {
    let mut ones = BTreeSet::new();
    let mut other = BTreeSet::new();
    each_expr(&d.body, &mut |e| if let E::Asg(op, a, v) = e {
        if let E::Id(i) = &**a {
            match (&**v, *op) {
                (E::Num(1, _), "+=") => _ = ones.insert(i.clone()),
                (E::Bin("+", x, k), "=") if x == a && **k == num(1) => _ = ones.insert(i.clone()),
                (E::Num(..), "=") => {}
                _ => _ = other.insert(i.clone()),
            }
        }
    });
    let cx = &d.cx;
    ones.retain(|i| !other.contains(i) && cx.vars.get(i).map_or(false, |t| t.ptr == 0));
    // the widths the target moves at each distance from a register other than $sp
    let mut at: BTreeMap<i64, BTreeSet<&str>> = BTreeMap::new();
    for l in asm.lines() {
        let t = l.rsplit("*/").next().unwrap_or(l).trim();
        let Some((op, rest)) = t.split_once(char::is_whitespace) else { continue };
        let op = match op { "sb" | "sh" | "sw" | "lbu" | "lhu" | "lw" | "lb" | "lh" => op, _ => continue };
        let Some((k, r)) = rest.rsplit(',').next().unwrap_or("").trim().split_once('(') else { continue };
        if !r.contains("sp") {
            at.entry(if k.is_empty() { 0 } else { number(k).unwrap_or(-1) }).or_default().insert(op);
        }
    }
    let word = |e: &E| cx.ty(e).map_or(false, |t| t.ptr == 1 && t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "M2C_UNK"));
    let byte = |e: E| un("*", cast(Ty::to("u8"), e));
    let step = |e: &E| matches!(e, E::Id(i) if ones.contains(i));
    // an address is a sum with a step in it, however it is cast
    let bare = |e: &E| { let mut e = e.clone(); while let E::Cast(_, x) = e { e = *x; } e };
    fn go(e: E, f: &dyn Fn(E) -> E) -> E {
        f(map_kids(e, &mut |k| go(k, f)))
    }
    let f = |e: E| match &e {
        E::Un("*", p) if cx.ty(&e).map_or(false, |t| t == Ty::of("s32")) => match bare(p) {
            E::Bin("+", a, i) if step(&i) => byte(bin("+", if cx.ty(&a).map_or(false, |t| t.ptr > 0) { cast(Ty::to("u8"), *a) } else { *a }, *i)),
            _ => e,
        },
        E::Index(p, k) if word(p) => match &**k {
            E::Num(k, _) => {
                let has = |k: i64, ops: &[&str]| at.get(&k).map_or(false, |x| ops.iter().any(|o| x.contains(o)));
                if *k > 0 && !has(k * 4, &["lw", "sw"]) && has(*k, &["sb", "lbu"]) { byte(bin("+", cast(Ty::to("u8"), (**p).clone()), num(*k))) } else { e }
            }
            _ => e,
        },
        _ => e,
    };
    map_body(&mut d.body, &mut |e| go(e, &f));
    // the first of those bytes, read without the step
    let mut first: Vec<E> = vec![];
    each_expr(&d.body, &mut |e| if let E::Un("*", p) = e {
        if let (E::Cast(t, x), true) = (&**p, cx.ty(e) == Some(Ty::of("u8"))) {
            if let (E::Bin("+", a, i), true) = (&**x, *t == Ty::to("u8")) {
                if step(i) { first.push(bare(a)); }
            }
        }
    });
    let g = |e: E| match &e {
        E::Un("*", p) if cx.ty(&e).map_or(false, |t| t == Ty::of("s32")) && first.contains(&bare(p)) => byte(bare(p)),
        _ => e,
    };
    map_body(&mut d.body, &mut |e| go(e, &g));
}

/// The switch with its arms in the order the draft has their code, for `-O1` moves none.
fn as_written(tests: &S, made: S) -> S {
    let S::Switch(on, body) = made else { return made };
    let mut order: Vec<String> = vec![];
    fn leaves(s: &S, on: &E, out: &mut Vec<String>) {
        for b in bodies(s) {
            match &b[..] {
                [x @ S::If(c, ..)] if uses(c, &show(on)) => leaves(x, on, out),
                b => {
                    let mut t = String::new();
                    print(b, 0, &mut t);
                    out.push(t);
                }
            }
        }
    }
    leaves(tests, &on, &mut order);
    let mut arms: Vec<Vec<S>> = vec![];
    let mut fresh = true;
    for s in body {
        let label = matches!(s, S::Case(_) | S::Default);
        if label && fresh {
            arms.push(vec![]);
        }
        fresh = !label;
        if let Some(a) = arms.last_mut() { a.push(s); }
    }
    arms.sort_by_key(|a| {
        // (`default` is written last, wherever the tests put its code in m2c's tree)
        if a.iter().any(|s| matches!(s, S::Default)) { return usize::MAX; }
        let mut b: &[S] = a;
        while matches!(b.first(), Some(S::Case(_) | S::Default)) { b = &b[1..]; }
        if matches!(b.last(), Some(S::Break)) { b = &b[..b.len() - 1]; }
        let mut t = String::new();
        print(b, 0, &mut t);
        order.iter().position(|o| *o == t).unwrap_or(usize::MAX - 1)
    });
    S::Switch(on, arms.into_iter().flatten().collect())
}

/// `t = e; if (t != 12) { if (t == 13) { t = 0; .. } } else { .. }`: m2c gave one name to a `switch`'s value and to the local an
/// arm sets, so the local gets the home the target stores to and nobody names, and the tests are the `switch` they were (`-O1`
/// keeps its value in a saved register for them).
fn switch_values(d: &mut Draft, asm: &str, f: i64) {
    // `if ((M & 15) != 12) { if ((M & 15) == 13) { .. } } else { .. }` without a name for the value is one too
    fn masked(b: &mut Vec<S>, cx: &mut Cx) {
        // `if (v != 12) { if (v == 13) { X } goto next; } Y`, Y to the end of the list, is a tree of tests as well
        for k in 0..b.len() {
            let S::If(E::Bin("==" | "!=", on, _), x, y) = &b[k] else { continue };
            let [S::If(E::Bin("==" | "!=", o, _), p, q), jump @ S::Goto(_)] = &x[..] else { continue };
            // (a `switch`'s arms stand in one list)
            let end = b[k + 1..].iter().position(|s| matches!(s, S::Case(_) | S::Default)).map_or(b.len(), |n| k + 1 + n);
            if o != on || !matches!(**on, E::Bin("&", ..)) || !y.is_empty() || !q.is_empty() || k + 1 == end || !ends(&b[k + 1..end]) {
                continue;
            }
            let mut p = p.clone();
            if !ends(&p) { p.push(jump.clone()); }
            let jump = jump.clone();
            let rest: Vec<S> = b.drain(k + 1..end).collect();
            if let S::If(_, x, y) = &mut b[k] {
                if let S::If(_, a, z) = &mut x[0] {
                    *a = p;
                    z.push(jump);
                }
                x.pop();
                *y = rest;
            }
            return masked(b, cx);
        }
        for s in b.iter_mut() {
            bodies_mut(s).into_iter().for_each(|x| masked(x, cx));
            let S::If(c, x, y) = &*s else { continue };
            let E::Bin("==" | "!=", on, k) = c else { continue };
            let nested = |b: &[S]| matches!(b, [S::If(E::Bin("==" | "!=", o, _), ..)] if o == on);
            if !matches!((&**on, &**k), (E::Bin("&", ..), E::Num(..))) || !pure(on) || !(nested(x) || nested(y)) {
                continue;
            }
            fn put(e: E, on: &E, to: &E) -> E {
                if e == *on { to.clone() } else { map_kids(e, &mut |k| put(k, on, to)) }
            }
            fn tests(s: &mut S, on: &E, to: &E) {
                if let S::If(E::Bin("==" | "!=", o, _), x, y) = s {
                    if **o == *on {
                        **o = to.clone();
                        for b in [x, y] {
                            if b.len() == 1 { tests(&mut b[0], on, to); }
                        }
                    }
                }
            }
            let (on, value) = ((**on).clone(), id("__value"));
            cx.vars.insert("__value".into(), Ty::of("s32"));
            let mut one = vec![s.clone()];
            tests(&mut one[0], &on, &value);
            let given = one[0].clone();
            if super::draft_switch::compare_trees(&mut one, cx) && matches!(one[0], S::Switch(..)) {
                let mut made = vec![as_written(&given, one.remove(0))];
                map_body(&mut made, &mut |e| put(e, &value, &on));
                *s = made.remove(0);
            }
            cx.vars.remove("__value");
        }
    }
    let kept = asm.lines().any(|l| l.contains("or ") && l.split("or ").nth(1).map_or(false, |x| x.trim_start().trim_start_matches('$').starts_with('s') && x.trim_end().ends_with("$zero"))) || asm.contains("move") && asm.contains("$s1, $t");
    if !kept {
        return;
    }
    masked(&mut d.body, &mut d.cx);
    // words the target moves in its frame that no local covers
    let mut free: BTreeSet<i64> = BTreeSet::new();
    for l in asm.lines().filter(|l| l.contains("($sp)") && l.contains("sw ")) {
        let at = l.split(',').last().and_then(|x| x.trim().strip_suffix("($sp)").and_then(number));
        free.extend(at.filter(|h| *h >= 0x40 && *h < f));
    }
    for v in &d.locals {
        if let Some(h) = home(&v.name) {
            let z = d.cx.unit.size(&v.ty).unwrap_or(4);
            free.retain(|x| *x + 4 <= h || *x >= h + z);
        }
    }
    fn sets_first(b: &[S], n: &str) -> bool {
        b.iter().find_map(|s| (count(std::slice::from_ref(s), n).0 > 0).then(|| matches!(s, S::Expr(E::Asg("=", a, v)) if **a == id(n) && !uses(v, n)))).unwrap_or(false)
    }
    /// The first arm below the tests that sets n before it reads it: that n is another local.
    fn split(b: &mut Vec<S>, n: &str, new: &str) -> bool {
        if sets_first(b, n) {
            map_body(b, &mut |e| subst(e, n, &id(new)));
            return true;
        }
        b.iter_mut().any(|s| matches!(s, S::If(..)) && bodies_mut(s).into_iter().any(|x| split(x, n, new)))
    }
    fn go(b: &mut Vec<S>, d: &mut (Vec<Var>, BTreeSet<i64>), cx: &mut Cx) {
        for k in 0..b.len().saturating_sub(1) {
            let n = match &b[k] {
                S::Expr(E::Asg("=", a, _)) => if let E::Id(n) = &**a { n.clone() } else { continue },
                _ => continue,
            };
            if !n.starts_with("temp_") || !matches!(&b[k + 1], S::If(c, ..) if uses(c, &n)) {
                continue;
            }
            if let (Some(h), 1) = (d.1.iter().next().copied(), d.1.len()) {
                let new = format!("sp{h:X}");
                if !cx.vars.contains_key(&new) && bodies_mut(&mut b[k + 1]).into_iter().any(|x| split(x, &n, &new)) {
                    d.1.clear();
                    d.0.push(Var { ty: Ty::of("s32"), name: new.clone(), init: None, storage: String::new() });
                    cx.vars.insert(new, Ty::of("s32"));
                }
            }
            let mut one = vec![b[k + 1].clone()];
            if super::draft_switch::compare_trees(&mut one, cx) {
                b[k + 1] = as_written(&b[k + 1], one.remove(0));
            }
        }
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| go(x, d, cx)));
    }
    let mut made = (vec![], free);
    go(&mut d.body, &mut made, &mut d.cx);
    d.locals.extend(made.0);
}

/// How often each function is called in the draft and in the target.
fn calls(b: &[S], out: &mut BTreeMap<String, i64>, by: i64) {
    each_expr(b, &mut |e| if let E::Call(f, _) = e { if let E::Id(n) = &**f { *out.entry(n.clone()).or_default() += by; } });
}

/// `if (p) { if (a) { if (x) goto next; F } else { if (y) goto next; G } break; } R next: step;` in a loop: F and G leave it
/// themselves, and what goes on needs no jump. (`-O1` holds a value over an `if`'s way through, but not over a label.)
fn arms_that_fall(b: &mut Vec<S>) {
    fn jumps(b: &[S], l: &str) -> usize {
        let mut n = 0;
        each(b, &mut |s| n += (*s == S::Goto(l.to_string())) as usize);
        n
    }
    /// b with `goto l` as the end and everything else leaving the loop.
    fn close(mut b: Vec<S>, l: &str) -> Option<Vec<S>> {
        for k in 0..b.len() {
            if jumps(&b[k..=k], l) == 0 {
                continue;
            }
            let after = b.split_off(k + 1);
            return match b.pop()? {
                S::Goto(_) => Some(b),
                S::If(c, x, y) => {
                    if x[..] == [S::Goto(l.to_string())] && y.is_empty() {
                        b.push(S::If(not(&c), close(after, l)?, vec![]));
                    } else {
                        let arm = |x: Vec<S>| if ends(&x) && jumps(&x, l) == 0 { Some(x) } else { close(x.into_iter().chain(after.iter().cloned()).collect(), l) };
                        // (what follows both arms is written twice only if it is a jump)
                        if after.len() > 1 { return None; }
                        b.push(S::If(c, arm(x)?, arm(y)?));
                    }
                    Some(b)
                }
                _ => None,
            };
        }
        if !ends(&b) {
            b.push(S::Break);
        }
        Some(b)
    }
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(arms_that_fall));
    for s in b.iter_mut() {
        let body = match s { S::Loop(x) | S::Do(x, _) | S::While(_, x) => x, _ => continue };
        for at in 0..body.len() {
            let S::Label(l) = body[at].clone() else { continue };
            for k in 0..at {
                let S::If(c, x, y) = &body[k] else { continue };
                let within = jumps(x, &l);
                if within == 0 || within != jumps(body, &l) || !y.is_empty() || x.last() != Some(&S::Break) {
                    continue;
                }
                if let Some(x) = close(x[..x.len() - 1].to_vec(), &l) {
                    let c = c.clone();
                    let mut rest: Vec<S> = body.splice(k..=at, []).collect();
                    rest.pop();
                    rest.remove(0);
                    body.insert(k, S::If(c, x, rest));
                }
                break;
            }
            break;
        }
    }
}

/// A `s32 *` of m2c's that has bytes read through it here and there, and words stored at an index the target doesn't scale:
/// bytes too.
fn byte_pointers(d: &mut Draft) {
    let words: Vec<String> = d.locals.iter().filter(|v| v.ty == Ty::to("s32")).map(|v| v.name.clone()).collect();
    for n in words {
        let own = id(&n);
        let mut bytes = false;
        let mut scaled = false;
        let mut other = false;
        let place = |e: &E, cx: &Cx| {
            let (l, t) = cx.address(e)?;
            (l.t.iter().any(|x| x.0 == own && x.1 == 1)).then_some((l, t))
        };
        each_expr(&d.body, &mut |e| if let Some((l, t)) = place(e, &d.cx) {
            let index = l.t.len() > 1;
            match (d.cx.unit.size(&t), index) {
                (Some(1), _) => bytes = true,
                (Some(4), true) if l.c == 0 && l.t.iter().all(|x| x.0 == own || x.1 == 4) => scaled = true,
                (_, true) => other = true,
                _ => {}
            }
        });
        if !bytes || !scaled || other {
            continue;
        }
        fn go(e: E, own: &E, cx: &Cx) -> E {
            if let E::Un("*", _) | E::Index(..) = &e {
                if let Some((l, t)) = cx.address(&e) {
                    if t == Ty::of("s32") && l.t.len() == 2 && l.t.iter().any(|x| x.0 == *own) {
                        let at = l.t.iter().find(|x| x.0 != *own).unwrap().0.clone();
                        return un("*", bin("+", cast(Ty::to("u8"), own.clone()), go(at, own, cx)));
                    }
                }
            }
            map_kids(e, &mut |k| go(k, own, cx))
        }
        let cx = &d.cx;
        map_body(&mut d.body, &mut |e| go(e, &own, cx));
    }
}

/// Two assignments to different globals beside each other, in the order the target takes their addresses. Site k of a symbol in
/// the draft is site k in the target, which holds when both have as many: `-O1` moves no code.
fn as_addressed(d: &mut Draft, asm: &str) {
    let mut sites: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (k, l) in asm.lines().enumerate() {
        if let Some(n) = l.split("%hi(").nth(1).and_then(|x| x.split(')').next()) {
            sites.entry(n.to_string()).or_default().push(k);
        }
    }
    fn globals(e: &E, cx: &Cx, out: &mut Vec<String>) {
        walk(e, &mut |e| if let E::Id(n) = e { if !cx.is_local(n) { out.push(n.clone()); } });
    }
    let mut all: BTreeMap<String, usize> = BTreeMap::new();
    each_expr(&d.body, &mut |e| if let E::Id(n) = e { if sites.contains_key(n) { *all.entry(n.clone()).or_default() += 1; } });
    all.retain(|n, k| sites[n].len() == *k);
    // what a statement stores to, if it is one global and nothing else happens in it
    fn store(s: &S, cx: &Cx) -> Option<(String, Vec<String>)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let (mut to, mut from) = (vec![], vec![]);
        globals(a, cx, &mut to);
        globals(v, cx, &mut from);
        let reads = |e: &E| { let mut n = 0; walk(e, &mut |e| n += matches!(e, E::Un("*", _) | E::Mem(..)) as usize); n };
        (to.len() == 1 && pure(a) && pure(v) && reads(v) == 0).then(|| (to.remove(0), from))
    }
    fn go(b: &mut Vec<S>, seen: &mut BTreeMap<String, usize>, all: &BTreeMap<String, usize>, sites: &BTreeMap<String, Vec<usize>>, cx: &Cx) {
        let mut k = 0;
        while k < b.len() {
            if let (Some((x, from)), Some((y, more))) = (store(&b[k], cx), b.get(k + 1).and_then(|s| store(s, cx))) {
                let at = |n: &String, seen: &BTreeMap<String, usize>| all.contains_key(n).then(|| sites[n].get(seen.get(n).copied().unwrap_or(0)).copied()).flatten();
                let free = x != y && !from.contains(&y) && !more.contains(&x) && !from.iter().any(|n| *n == x);
                if let (true, Some(p), Some(q)) = (free, at(&x, seen), at(&y, seen)) {
                    if q < p && p - q < 16 {
                        b.swap(k, k + 1);
                    }
                }
            }
            for e in own(&b[k]) {
                walk(e, &mut |e| if let E::Id(n) = e { *seen.entry(n.clone()).or_default() += 1; });
            }
            bodies_mut(&mut b[k]).into_iter().for_each(|x| go(x, seen, all, sites, cx));
            k += 1;
        }
    }
    go(&mut d.body, &mut BTreeMap::new(), &all, &sites, &d.cx);
}

/// `x += f(); g(.., temp_t0, ..);` with a temporary nothing sets: the register the sum was in, x.
fn never_set(d: &mut Draft) {
    let lost: Vec<String> = d.locals.iter().filter(|v| v.name.starts_with("temp_") && matches!(count(&d.body, &v.name), (1.., 0))).map(|v| v.name.clone()).collect();
    fn go(b: &mut Vec<S>, n: &str, cx: &Cx) {
        for k in 1..b.len() {
            if !own(&b[k]).iter().any(|e| uses(e, n)) {
                continue;
            }
            if let S::Expr(E::Asg(_, a, v)) = &b[k - 1] {
                if let (E::Id(x), E::Bin(..)) = (&**a, &**v) {
                    if cx.is_local(x) && cx.vars.get(n) == cx.vars.get(x) && !own(&b[k]).iter().any(|e| uses(e, x)) {
                        let x = id(x);
                        let mut one = vec![b[k].clone()];
                        map_body(&mut one, &mut |e| subst(e, n, &x));
                        b[k] = one.remove(0);
                    }
                }
            }
        }
        b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| go(x, n, cx)));
    }
    for n in lost {
        go(&mut d.body, &n, &d.cx);
    }
}

fn signed(t: &str) -> Option<i64> {
    match t.strip_prefix('-') { Some(t) => number(t).map(|n| -n), None => number(t) }
}

/// `sp15C = sp1D4; sp160 = sp1D0 + 10;` in the order the target loads what they are set from.
fn as_loaded(d: &mut Draft, asm: &str) {
    let v = code(asm);
    let at = |op: &str, h: i64| -> Vec<usize> {
        v.iter().enumerate().filter(|(_, x)| x.0 == op && x.1.get(1).and_then(|m| m.strip_suffix("($sp)")).and_then(number) == Some(h)).map(|x| x.0).collect()
    };
    fn set(s: &S) -> Option<(i64, i64)> {
        let S::Expr(E::Asg("=", a, v)) = s else { return None };
        let E::Id(to) = &**a else { return None };
        let from = match &**v {
            E::Id(n) => n,
            E::Bin("+" | "-", x, k) if matches!(**k, E::Num(..)) => if let E::Id(n) = &**x { n } else { return None },
            _ => return None,
        };
        Some((home(to)?, home(from)?))
    }
    each_list(&mut d.body, &mut |b| for k in 1..b.len() {
        let (Some((a, x)), Some((c, y))) = (set(&b[k - 1]), set(&b[k])) else { continue };
        if x == y || a == c || a == y || c == x {
            continue;
        }
        // where both are stored close together, the loads before
        let near = at("sw", a).into_iter().find_map(|p| at("sw", c).into_iter().find(|q| p.abs_diff(*q) < 32).map(|q| p.min(q)));
        let Some(p) = near else { continue };
        let load = |h: i64| at("lw", h).into_iter().filter(|k| *k < p + 32 && k + 32 > p).next();
        if let (Some(i), Some(j)) = (load(x), load(y)) {
            if j < i && i - j < 8 {
                b.swap(k - 1, k);
            }
        }
    });
}

fn each_list(b: &mut Vec<S>, f: &mut dyn FnMut(&mut Vec<S>)) {
    f(b);
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| each_list(x, f)));
}

/// `M = (e << 4) | (M & 15);`: IDO works out the operand that takes more registers first and names it first in `or`, and m2c
/// writes what it reads there. It is `(M & 15) | (e << 4)` in the source.
fn packed_stores(b: &mut Vec<S>, cx: &Cx) {
    each_list(b, &mut |b| for s in b.iter_mut() {
        let S::Expr(E::Asg("=", a, v)) = s else { continue };
        let mut e = &mut **v;
        while let E::Cast(_, x) = e { e = &mut **x; }
        let E::Bin("|", x, y) = e else { continue };
        let kept = |e: &E| match { let mut e = e; while let E::Cast(_, x) = e { e = &**x; } e } { E::Bin("&", m, k) if matches!(**k, E::Num(..)) => cx.address(m), e => cx.address(e) };
        let shifted = matches!(&**x, E::Bin("*" | "<<", _, k) if matches!(**k, E::Num(..)));
        if shifted && kept(y).is_some() && kept(y) == cx.address(a) {
            // `((M >> 4) & 15 & ~e) << 4` the same way
            if let E::Bin("*" | "<<", v, _) = &mut **x {
                if let E::Bin("&", p, q) = &mut **v {
                    if matches!(**q, E::Un("~", _)) { std::mem::swap(p, q); }
                }
            }
            std::mem::swap(x, y);
        }
    });
}

/// The target's instructions, operation and operands.
fn code(asm: &str) -> Vec<(&str, Vec<&str>)> {
    asm.lines().filter_map(|l| {
        let t = l.rsplit("*/").next()?.trim();
        if t.is_empty() || t.starts_with('.') || t.starts_with("glabel") {
            return None;
        }
        let (op, rest) = t.split_once(char::is_whitespace).unwrap_or((t, ""));
        Some((op, rest.split(',').map(|x| x.trim()).collect()))
    }).collect()
}

/// `x < 15` where the target takes 15 off and looks at the sign, or adds 15 and compares with 30: `x - 15 < 0`, `x + 15 < 30`.
/// m2c moves the constant over, which `-O1` doesn't.
fn sums_compared(d: &mut Draft, asm: &str) {
    let v = code(asm);
    let mut sums: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    let mut plain = BTreeSet::new();
    for k in 0..v.len() {
        let (op, a) = &v[k];
        if *op == "slti" && a.len() == 3 {
            plain.extend(number(a[2]));
        }
        if *op != "addiu" || a.len() != 3 || a[0] == a[1] || a[1].contains("zero") {
            continue;
        }
        let (Some(c), Some((next, b))) = (signed(a[2]), v.get(k + 1)) else { continue };
        if c < 0 && matches!(*next, "bgez" | "bltz") && b[0] == a[0] {
            sums.insert(-c, (c, 0));
        }
        if *next == "slti" && b.len() == 3 && b[1] == a[0] {
            // (one is a loop's step)
            if let Some(n) = number(b[2]).filter(|_| c.abs() > 1) { sums.entry(n - c).or_insert((c, n)); }
        }
    }
    fn go(e: E, sums: &BTreeMap<i64, (i64, i64)>, plain: &BTreeSet<i64>) -> E {
        match map_kids(e, &mut |k| go(k, sums, plain)) {
            E::Bin(op @ ("<" | ">="), x, k) => match &*k {
                // (m2c writes a constant it worked out in decimal, one it read in hex)
                E::Num(n, t) if sums.contains_key(n) && (!plain.contains(n) || *n > 9 && *t == n.to_string()) && !matches!(&*x, E::Bin("+" | "-", ..) | E::Un("++", _)) => {
                    let (c, z) = sums[n];
                    bin(op, if c < 0 { bin("-", *x, num(-c)) } else { bin("+", *x, num(c)) }, num(z))
                }
                _ => E::Bin(op, x, k),
            },
            e => e,
        }
    }
    map_body(&mut d.body, &mut |e| go(e, &sums, &plain));
}

/// `if (x != 5) { rest }` with nothing after it, where the target branches to its end and then loads again what it had in a
/// register: `if (x == 5) { return; } rest`. (`-O1` forgets its registers after a `return`.)
fn early_returns(d: &mut Draft, asm: &str) {
    let v = code(asm);
    let lines: Vec<&str> = asm.lines().map(|l| l.trim()).collect();
    // the labels right before the registers are restored
    let mut last = BTreeSet::new();
    for (k, l) in lines.iter().enumerate() {
        if l.starts_with('.') && l.ends_with(':') {
            let next = lines[k + 1..].iter().find(|l| !(l.is_empty() || l.starts_with('.')));
            if next.map_or(false, |l| l.contains("lw ") && l.contains("$ra")) {
                last.insert(l.trim_end_matches(':').to_string());
            }
        }
    }
    let mut at = BTreeSet::new();
    for k in 4..v.len().saturating_sub(2) {
        let (op, a) = &v[k];
        if *op != "beq" || a.len() != 3 || !last.contains(a[2]) || v[k + 1].0 != "nop" || v[k + 2].0 != "lw" || !v[k + 2].1[1].ends_with("($sp)") {
            continue;
        }
        let before = &v[k - 4..k];
        if let Some(n) = before.iter().rev().find(|x| x.0 == "addiu" && x.1[0] == "$at" && x.1[1] == "$zero").and_then(|x| number(x.1[2])) {
            if before.iter().any(|x| x.0 == "lw" && x.1[1] == v[k + 2].1[1]) {
                at.insert(n);
            }
        }
    }
    fn go(b: &mut Vec<S>, at: &BTreeSet<i64>) {
        while matches!(b.last(), Some(S::Return(None))) {
            b.pop();
        }
        let hit = matches!(b.last(), Some(S::If(E::Bin("!=", _, k), x, y)) if y.is_empty() && x.len() > 1 && matches!(&**k, E::Num(n, _) if at.contains(n)));
        if hit {
            if let Some(S::If(c, x, _)) = b.pop() {
                b.push(S::If(not(&c), vec![S::Return(None)], vec![]));
                b.extend(x);
            }
        }
        if let Some(S::If(_, x, y)) = b.last_mut() {
            go(x, at);
            go(y, at);
        }
    }
    let kept = d.body.clone();
    if !at.is_empty() && d.func.ret.ptr == 0 && d.func.ret.base == "void" {
        go(&mut d.body, &at);
        // (nothing found: the returns stay as written)
        let n = |b: &[S]| { let mut n = 0; each(b, &mut |s| n += matches!(s, S::If(_, x, _) if x[..] == [S::Return(None)]) as usize); n };
        if n(&d.body) == n(&kept) {
            d.body = kept;
        }
    }
}

/// The calls the draft has more often than the target. A function whose name in the target can't be told is not counted.
fn too_often(d: &Draft, asm: &str) -> BTreeMap<String, i64> {
    let names = listed(&d.body, &|n| d.cx.is_local(n), asm);
    let mut over: BTreeMap<String, i64> = BTreeMap::new();
    calls(&d.body, &mut over, 1);
    over.retain(|n, _| names.contains_key(n));
    for l in asm.lines() {
        if let Some(n) = l.split("jal ").nth(1).and_then(|x| x.split_whitespace().next()) {
            names.iter().filter(|x| x.1 == n).for_each(|x| *over.entry(x.0.clone()).or_default() -= 1);
        }
    }
    over
}

/// Whether the target has fewer of the calls in `b` than the draft, by all that are there; then they are counted as gone.
fn spare(b: &[S], over: &mut BTreeMap<String, i64>) -> bool {
    let mut here = BTreeMap::new();
    calls(b, &mut here, 1);
    let yes = !here.is_empty() && here.iter().all(|(n, k)| over.get(n).copied().unwrap_or(0) >= *k);
    if yes {
        here.iter().for_each(|(n, k)| *over.entry(n.clone()).or_default() -= k);
    }
    yes
}

/// `while (..) { .. if (x) { free(p); return; } } free(p); return;`, with one call too many: the inner copy is m2c's for a jump
/// out of the loop, which is `break`.
fn exits_twice(b: &mut Vec<S>, over: &mut BTreeMap<String, i64>) {
    fn leave(b: &mut Vec<S>, tail: &[S], over: &mut BTreeMap<String, i64>) {
        if b.len() >= tail.len() && b[b.len() - tail.len()..] == *tail && spare(tail, over) {
            b.truncate(b.len() - tail.len());
            b.push(S::Break);
            return;
        }
        // (a `break` in a loop or switch below leaves that one)
        for s in b.iter_mut() {
            if let S::If(_, x, y) = s {
                leave(x, tail, over);
                leave(y, tail, over);
            }
        }
    }
    for k in 0..b.len() {
        bodies_mut(&mut b[k]).into_iter().for_each(|x| exits_twice(x, over));
        let Some(end) = b[k + 1..].iter().position(|s| matches!(s, S::Return(_))).filter(|n| *n < 6) else { continue };
        let tail = b[k + 1..=k + 1 + end].to_vec();
        if matches!(b[k], S::Loop(_) | S::Do(..) | S::While(..) | S::For(..)) {
            bodies_mut(&mut b[k]).into_iter().for_each(|x| leave(x, &tail, over));
        }
    }
}

/// A `default` arm that is another arm over again, but for a mask, and with calls the target hasn't that many of: m2c's copy of
/// the arm for a jump it lost. The `default` goes.
fn arms_twice(b: &mut Vec<S>, over: &mut BTreeMap<String, i64>) {
    fn unmasked(e: E) -> E {
        match map_kids(e, &mut unmasked) {
            E::Bin("&", x, k) if matches!(*k, E::Num(..)) => *x,
            e => e,
        }
    }
    for s in b.iter_mut() {
        bodies_mut(s).into_iter().for_each(|x| arms_twice(x, over));
        let S::Switch(_, body) = s else { continue };
        let mut arms: Vec<(usize, usize)> = vec![];
        for (k, s) in body.iter().enumerate() {
            if matches!(s, S::Case(_) | S::Default) && (k == 0 || !matches!(body[k - 1], S::Case(_) | S::Default)) {
                arms.push((k, k));
            }
            if let Some(a) = arms.last_mut() { a.1 = k + 1; }
        }
        let bare = |a: (usize, usize)| {
            let mut v: Vec<S> = body[a.0..a.1].iter().filter(|s| !matches!(s, S::Case(_) | S::Default)).cloned().collect();
            map_body(&mut v, &mut unmasked);
            let mut t = String::new();
            print(&v, 0, &mut t);
            t
        };
        let Some(own) = arms.iter().copied().find(|a| matches!(body[a.0], S::Default)) else { continue };
        if !arms.iter().any(|a| *a != own && bare(*a) == bare(own)) || !spare(&body[own.0..own.1], over) {
            continue;
        }
        body.drain(own.0..own.1);
    }
}

/// `do { .. } while (i + 1 < n);` in which nothing steps i: m2c lost the store in the branch's slot.
fn lost_steps(b: &mut Vec<S>) {
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(lost_steps));
    for s in b.iter_mut() {
        let (mut x, c) = match s {
            S::Do(x, c) => (x.clone(), c.clone()),
            S::Loop(x) => match x.last() {
                Some(S::If(c, a, y)) if a[..] == [S::Break] && y.is_empty() && !has_continue(x) => (x[..x.len() - 1].to_vec(), not(c)),
                _ => continue,
            },
            _ => continue,
        };
        let E::Bin("<" | "<=" | "!=", v, n) = &c else { continue };
        let E::Bin("+", i, k) = &**v else { continue };
        let E::Id(name) = &**i else { continue };
        if **k != num(1) || uses(n, name) || count(&x, name).1 > 0 {
            continue;
        }
        x.push(asg((**i).clone(), (**v).clone()));
        x.push(S::If(not(&subst_sum(c.clone(), name)), vec![S::Break], vec![]));
        *s = S::Loop(x);
    }
}

fn subst_sum(e: E, i: &str) -> E {
    if e == bin("+", id(i), num(1)) { id(i) } else { map_kids(e, &mut |k| subst_sum(k, i)) }
}

/// A global word the target only reaches through its whole address in a register (`addiu $t3, $t3, %lo(D)`, then `0($t3)`), which
/// `-O1` does for an element of an array and never for a plain word: `D[0]`, and `D[i]` for `(&D)[i]`.
fn global_arrays(source: &[char], d: &mut Draft, asm: &str) -> Text {
    let mut names = BTreeSet::new();
    each_expr(&d.body, &mut |e| if let E::Asg(_, a, _) = e { if let E::Id(n) = &**a { if !d.cx.is_local(n) { names.insert(n.clone()); } } });
    // (only what stands above the function)
    let mut text: String = source[..d.func.start].iter().collect();
    for n in names {
        let lo = format!("%lo({n})");
        // straight from `lui`, with no index added on the way
        let lines: Vec<&str> = asm.lines().collect();
        let direct = lines.iter().enumerate().any(|(k, l)| {
            let Some((_, r)) = l.split_once(&format!("{lo}(")) else { return false };
            let r = r.trim_end().trim_end_matches(')');
            for b in lines[..k].iter().rev().take(24) {
                if b.contains("addu ") && b.split("addu ").nth(1).map_or(false, |x| x.trim_start().starts_with(&format!("{r},"))) {
                    return false;
                }
                if b.contains("lui ") && b.contains(&format!("%hi({n})")) && b.contains(&format!("{r},")) {
                    return true;
                }
            }
            true
        });
        let through = asm.lines().any(|l| l.contains("addiu") && l.contains(&lo));
        let Some(ty) = d.cx.unit.globals.get(&n).filter(|t| t.dims.is_empty() && t.func.is_none()).cloned() else { continue };
        let old = format!("extern {};", ty.declare(&n));
        if direct || !through || text.matches(&old).count() != 1 {
            continue;
        }
        let many = Ty { dims: vec![-1], ..ty };
        text = text.replace(&old, &format!("extern {};", many.declare(&n)));
        fn go(e: E, n: &str) -> E {
            match e {
                E::Un("&", x) if *x == id(n) => id(n),
                E::Id(x) if x == n => E::Index(Box::new(id(n)), Box::new(num(0))),
                e => map_kids(e, &mut |k| go(k, n)),
            }
        }
        map_body(&mut d.body, &mut |e| go(e, &n));
        d.cx.unit.globals.insert(n, many);
    }
    text.chars().chain(source[d.func.start..].iter().copied()).collect()
}

/// `t = e;`, t set nowhere else: e at each read of t, while what stands between changes nothing e reads.
fn fold_temporaries(d: &mut Draft) {
    let names: Vec<String> = d.locals.iter().filter(|v| (v.name.starts_with("temp_") || v.name.starts_with("var_")) && v.storage != "register" && v.ty.dims.is_empty()).map(|v| v.name.clone()).collect();
    for n in names {
        set_in_test(&mut d.body, &n);
        let (all, sets) = count(&d.body, &n);
        if sets != 1 || all < 2 {
            continue;
        }
        fn go(b: &mut Vec<S>, n: &str, all: usize, cx: &Cx) -> bool {
            for k in 0..b.len() {
                if let S::Expr(E::Asg("=", a, v)) = &b[k] {
                    if **a == id(n) {
                        // every read is in what follows, up to the last of them
                        let mut left = all - 1;
                        let mut end = k + 1;
                        while end < b.len() && left > 0 {
                            left -= count(&b[end..=end], n).0.min(left);
                            end += 1;
                        }
                        let (names, stores) = writes(&b[k + 1..end.max(k + 1) - usize::from(end > k + 1)]);
                        let changed = names.iter().any(|x| uses(v, x)) || stores && cx.loads(v) || !pure(v);
                        if left > 0 || changed || end == k + 1 {
                            return true;
                        }
                        // the last statement may store after its reads: only in a plain statement or below its test
                        let last = std::slice::from_ref(&b[end - 1]);
                        let own_reads = own(&last[0]).iter().map(|e| { let mut c = 0; walk(e, &mut |x| c += (*x == id(n)) as usize); c }).sum::<usize>();
                        let (last_names, last_stores) = writes(last);
                        if own_reads < count(last, n).0 && (last_names.iter().any(|x| uses(v, x)) || last_stores && cx.loads(v)) && !settled(last, n, v, cx) {
                            return true;
                        }
                        let v = (**v).clone();
                        let mut rest = b.split_off(k + 1);
                        b.pop();
                        map_body(&mut rest, &mut |e| subst(e, n, &v));
                        b.append(&mut rest);
                        return true;
                    }
                }
                if bodies_mut(&mut b[k]).into_iter().any(|x| go(x, n, all, cx)) {
                    return true;
                }
            }
            false
        }
        go(&mut d.body, &n, all, &d.cx);
    }
}

/// `a || (t = v, t == 8) || t == 7`, with t read nowhere else: v at each read.
fn set_in_test(b: &mut Vec<S>, n: &str) {
    let (all, sets) = count(b, n);
    if sets != 1 {
        return;
    }
    fn value(e: &E, n: &str) -> Option<E> {
        match e {
            E::Comma(a, _) if matches!(&**a, E::Asg("=", t, v) if **t == id(n) && pure(v) && !uses(v, n)) => {
                if let E::Asg(_, _, v) = &**a { Some((**v).clone()) } else { None }
            }
            e => kids(e).into_iter().find_map(|k| value(k, n)),
        }
    }
    fn go(e: E, n: &str, v: &E) -> E {
        match e {
            E::Comma(a, x) if matches!(&*a, E::Asg("=", t, _) if **t == id(n)) => go(*x, n, v),
            E::Id(x) if x == n => v.clone(),
            e => map_kids(e, &mut |k| go(k, n, v)),
        }
    }
    let mut found = None;
    each(b, &mut |s| for e in own(s) {
        if let (Some(v), None) = (value(e, n), &found) {
            let mut here = 0;
            let mut writes = false;
            walk(e, &mut |x| {
                here += (*x == id(n)) as usize;
                writes |= matches!(x, E::Call(..) | E::Post(..) | E::Un("++" | "--", _)) || matches!(x, E::Asg(_, a, _) if **a != id(n));
            });
            if here == all && !writes {
                found = Some(v);
            }
        }
    });
    if let Some(v) = found {
        map_body(b, &mut |e| if uses(&e, n) { go(e, n, &v) } else { e });
    }
}

/// `t = X + 1; X = t; if (t < n)`: X in memory says it itself.
fn memory_steps(b: &mut Vec<S>, cx: &Cx) {
    for k in 0..b.len().saturating_sub(1) {
        let pair = match (&b[k], &b[k + 1]) {
            (S::Expr(E::Asg("=", t, v)), S::Expr(E::Asg("=", x, w))) => match (&**t, &**x, &**v) {
                (E::Id(t), E::Id(x), E::Bin("+" | "-", a, n)) if **w == id(t) && **a == id(x) && matches!(**n, E::Num(..)) && cx.is_local(t) && !cx.func_params.contains(t) && t != x => Some((t.clone(), x.clone(), (**v).clone())),
                _ => None,
            },
            _ => None,
        };
        let Some((t, x, v)) = pair else { continue };
        // read again only until x or t changes, in this list
        let rest = &b[k + 2..];
        let (set, stores) = writes(rest);
        if set.contains(&x) || set.contains(&t) || stores && !cx.is_local(&x) {
            continue;
        }
        b.splice(k..k + 2, [asg(id(&x), v)]);
        let mut rest = b.split_off(k + 1);
        map_body(&mut rest, &mut |e| subst(e, &t, &id(&x)));
        b.append(&mut rest);
        break;
    }
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|x| memory_steps(x, cx)));
}

/// `i = a; do { .. i = i + 1; } while (i < n);`, run at least once or below `if (a < n)`, as `for (i = a; i < n; i++) { .. }`. The
/// counter may be a global.
fn counted_loops(b: &mut Vec<S>) {
    fn put(e: &E, i: &str, a: &E) -> E {
        subst(e.clone(), i, a)
    }
    let holds = |t: &E, i: &str, a: &E| match put(t, i, a) {
        E::Bin(op, x, y) => match (&*x, &*y) {
            (E::Num(x, _), E::Num(y, _)) => match op {
                "<" => x < y,
                "<=" => x <= y,
                "!=" => x != y,
                _ => false,
            },
            _ => false,
        },
        _ => false,
    };
    // the test that ends the loop, its counter, and the body without either
    fn ended(s: &S) -> Option<(E, String, Vec<S>)> {
        if let S::Do(l, t) = s {
            let mut l = l.clone();
            l.push(S::If(not(t), vec![S::Break], vec![]));
            return ended(&S::Loop(l));
        }
        let S::Loop(l) = s else { return None };
        let (S::If(c, x, y), S::Expr(E::Asg("=", i, v))) = (l.last()?, l.get(l.len().checked_sub(2)?)?) else { return None };
        let E::Id(i) = &**i else { return None };
        if !matches!(x[..], [S::Break]) || !y.is_empty() || **v != bin("+", id(i), num(1)) || !uses(c, i) || has_continue(&l[..l.len() - 2]) {
            return None;
        }
        let t = not(c);
        matches!(&t, E::Bin("<" | "<=" | "!=", x, _) if **x == id(i)).then(|| (t, i.clone(), l[..l.len() - 2].to_vec()))
    }
    b.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(counted_loops));
    let mut k = 1;
    while k < b.len() {
        let start = match &b[k - 1] {
            S::Expr(E::Asg("=", i, a)) if pure(a) => if let E::Id(i) = &**i { Some((i.clone(), (**a).clone())) } else { None },
            _ => None,
        };
        let made = start.and_then(|(i, a)| {
            let (t, j, body) = match &b[k] {
                S::If(c, x, y) if y.is_empty() && x.len() == 1 => {
                    let (t, j, body) = ended(&x[0])?;
                    let first = put(&t, &j, &a);
                    let flipped = match (&first, c) {
                        (E::Bin("<", x, y), E::Bin(">", p, q)) => x == q && y == p,
                        // `n != 0` for an unsigned n
                        (E::Bin("<", x, y), E::Bin("!=", p, q)) => **x == num(0) && x == q && match &**p { E::Cast(_, p) => p == y, _ => false } || **x == num(0) && x == q && p == y,
                        (x, y) => x == y,
                    };
                    // the same test, whatever a cast says of n
                    let bare = |e: &E| { let mut e = e.clone(); while let E::Cast(_, x) = e { e = *x; } e };
                    let near = match (&first, c) {
                        (E::Bin("<", x, y), E::Bin("!=" | ">", p, q)) => bare(x) == bare(q) && bare(y) == bare(p) && **x == num(0),
                        _ => false,
                    };
                    (flipped || near || *c == put(&t, &j, &id(&i)) && i == j).then_some((t, j, body))?
                }
                s => {
                    let (t, j, body) = ended(s)?;
                    holds(&t, &j, &a).then_some((t, j, body))?
                }
            };
            (i == j).then(|| S::For(Some(E::Asg("=", Box::new(id(&i)), Box::new(a))), Some(t), Some(E::Post("++", Box::new(id(&i)))), body))
        });
        match made {
            Some(f) => _ = b.splice(k - 1..=k, [f]),
            None => {
                // no start beside it: the step is in the test, and its value isn't read again
                if let Some((t, i, mut body)) = ended(&b[k]) {
                    if let E::Bin(op, _, n) = t {
                        body.push(S::If(not(&E::Bin(op, Box::new(un("++", id(&i))), n)), vec![S::Break], vec![]));
                        b[k] = S::Loop(body);
                    }
                }
                k += 1;
            }
        }
    }
}

/// Whether in every list below, the reads of n come before anything that changes what `v` reads.
fn settled(b: &[S], n: &str, v: &E, cx: &Cx) -> bool {
    fn go(b: &[S], n: &str, v: &E, cx: &Cx, changed: &mut bool) -> bool {
        for s in b {
            let reads = own(s).iter().any(|e| uses(e, n));
            if reads && *changed {
                return false;
            }
            if let S::Loop(x) | S::While(_, x) | S::Do(x, _) | S::For(_, _, _, x) = s {
                let (names, stores) = writes(x);
                if count(x, n).0 > 0 && (names.iter().any(|x| uses(v, x)) || stores && cx.loads(v)) {
                    return false;
                }
            }
            let before = *changed;
            let mut after = before;
            for x in bodies(s) {
                let mut c = before;
                if !go(x, n, v, cx, &mut c) {
                    return false;
                }
                after |= c && !ends(x);
            }
            if bodies(s).is_empty() {
                let (names, stores) = writes(std::slice::from_ref(s));
                after |= names.iter().any(|x| uses(v, x)) || stores && cx.loads(v);
            }
            *changed = after;
        }
        true
    }
    go(b, n, v, cx, &mut false)
}

/// What is read, written or passed at each distance from a cell whose address is taken.
fn members(d: &Draft, cell: &str, at: i64, next: i64) -> Option<(BTreeMap<i64, Ty>, i64)> {
    let mut m: BTreeMap<i64, Ty> = BTreeMap::new();
    let mut end = 0;
    let own = un("&", id(cell));
    let mut good = true;
    let mut put = |k: i64, t: Ty, z: i64| {
        end = end.max(k + z);
        let old = m.entry(k).or_insert(t.clone());
        if old.dims.is_empty() && !t.dims.is_empty() {
            *old = t;
        }
    };
    each_expr(&d.body, &mut |e| {
        if let E::Call(_, v) = e {
            for (j, a) in v.iter().enumerate() {
                let l = d.cx.lin(a);
                if l.t[..] == [(own.clone(), 1)] && l.c > 0 {
                    match v.get(j + 1) {
                        Some(E::Num(n @ 1..=0x400, _)) => put(l.c, Ty { dims: vec![*n], ..Ty::of("u8") }, *n),
                        _ => put(l.c, Ty { dims: vec![1], ..Ty::of("u8") }, 1),
                    }
                }
            }
        }
        if let E::Un("*", _) = e {
            if let Some((l, t)) = d.cx.address(e) {
                if l.t[..] == [(own.clone(), 1)] {
                    match d.cx.unit.size(&t) {
                        Some(z) => put(l.c, t, z),
                        None => good = false,
                    }
                } else if l.t.iter().any(|x| x.0 == own) {
                    good = false;
                }
            }
        }
    });
    let first = d.locals.iter().find(|v| v.name == cell)?.ty.clone();
    put(0, first.clone(), d.cx.unit.size(&first)?);
    // the cells above that m2c gave names of their own
    for v in &d.locals {
        if let Some(h) = home(&v.name).filter(|h| *h > at && *h < next.min(at + end)) {
            let z = d.cx.unit.size(&v.ty)?;
            end = end.max(h - at + z);
            m.entry(h - at).or_insert(v.ty.clone());
        }
    }
    let mut far = 0;
    let all: Vec<(i64, i64)> = m.iter().map(|(k, t)| (*k, d.cx.unit.size(t).unwrap_or(4))).collect();
    for (k, z) in &all {
        good &= *k >= far;
        far = k + z;
    }
    good.then_some((m, (far + 3) / 4 * 4))
}

/// Cells passed by address as records.
fn frame_records(d: &mut Draft, f: i64) -> Option<()> {
    let mut homes: Vec<(i64, String)> = d.locals.iter().filter_map(|v| Some((home(&v.name)?, v.name.clone()))).collect();
    homes.sort();
    let mut passed = BTreeSet::new();
    each_expr(&d.body, &mut |e| if let E::Un("&", x) = e { if let E::Id(n) = &**x { if home(n).is_some() { passed.insert(n.clone()); } } });
    let lone = |d: &Draft, n: &str| d.locals.iter().any(|v| v.name == n && v.ty.dims.is_empty() && v.ty.ptr == 0);
    for n in passed {
        if !lone(d, &n) {
            continue;
        }
        let at = home(&n)?;
        // up to the next cell that is passed itself
        let next = homes.iter().map(|h| h.0).find(|h| *h > at && d.locals.iter().any(|v| home(&v.name) == Some(*h) && !v.ty.dims.is_empty())).unwrap_or(f);
        let (m, size) = members(d, &n, at, next)?;
        if m.len() < 2 || at + size > f {
            continue;
        }
        let name = (0..).map(|k| if k == 0 { format!("Frame_{n}") } else { format!("Frame_{n}_{k}") }).find(|x| !d.cx.unit.typedefs.contains_key(x) && !d.cx.vars.contains_key(x))?;
        let mut text = String::from("typedef struct {\n");
        let mut made = vec![];
        let mut far = 0;
        for (k, t) in &m {
            let z = d.cx.unit.size(t)?;
            if *k > far {
                // room the compiler leaves for alignment needs no name, more does
                let grain = t.dims.first().map_or(z, |c| z / c).clamp(1, 4);
                if (far + grain - 1) / grain * grain != *k {
                    text += &format!("    u8 pad{far:X}[0x{:X}];\n", k - far);
                }
            }
            text += &format!("    {};\n", t.declare(&format!("unk{k:X}")));
            made.push(Member { name: format!("unk{k:X}"), ty: t.clone(), at: *k });
            far = k + z;
        }
        text += &format!("}} {name};");
        // one shape, one type
        let same = d.cx.unit.local.iter().find_map(|t| {
            let (body, tail) = t.rsplit_once("} ")?;
            (text.rsplit_once("} ")?.0 == body).then(|| tail.trim_end_matches(';').to_string())
        });
        let name = match same {
            Some(s) => s,
            None => {
                d.cx.unit.local.push(text);
                d.cx.unit.records.insert(name.clone(), Record { members: made, size, align: 4 });
                d.cx.unit.typedefs.insert(name.clone(), Ty::of(&name));
                name
            }
        };
        let own = un("&", id(&n));
        let member = |k: i64| E::Mem(Box::new(id(&n)), format!("unk{k:X}"), false);
        fn go(e: E, own: &E, cx: &Cx, at: i64, m: &BTreeMap<i64, Ty>, member: &dyn Fn(i64) -> E) -> E {
            let bare = |k: i64| {
                let x = member(k);
                if m[&k].dims.is_empty() { un("&", x) } else { x }
            };
            match &e {
                E::Un("*", _) => {
                    if let Some((l, t)) = cx.address(&e) {
                        if l.t[..] == [(own.clone(), 1)] {
                            if let Some(own) = m.get(&l.c) {
                                return if own.dims.is_empty() { member(l.c) } else { let _ = &t; E::Index(Box::new(member(l.c)), Box::new(num(0))) };
                            }
                        }
                    }
                }
                E::Bin("+", ..) | E::Cast(..) => {
                    let l = cx.lin(&e);
                    if l.t[..] == [(own.clone(), 1)] && l.c > 0 && m.contains_key(&l.c) {
                        return bare(l.c);
                    }
                }
                E::Un("&", _) if e == *own => return e,
                E::Id(x) => {
                    if let Some(k) = home(x).map(|h| h - at).filter(|k| m.contains_key(k)) {
                        return member(k);
                    }
                }
                _ => {}
            }
            map_kids(e, &mut |k| go(k, own, cx, at, m, member))
        }
        map_body(&mut d.body, &mut |e| go(e, &own, &d.cx, at, &m, &member));
        let ty = Ty::of(&name);
        d.locals.retain(|v| home(&v.name).map_or(true, |h| h == at || h < at || h >= at + size));
        d.locals.iter_mut().filter(|v| v.name == n).for_each(|v| v.ty = ty.clone());
        d.cx.vars.insert(n.clone(), ty);
    }
    Some(())
}

/// The declarations by home, from the top of the frame down.
fn by_home(d: &mut Draft, f: i64) -> Option<()> {
    let used: BTreeSet<String> = {
        let mut u = BTreeSet::new();
        each_expr(&d.body, &mut |e| if let E::Id(n) = e { u.insert(n.clone()); });
        u
    };
    d.locals.retain(|v| used.contains(&v.name));
    let (mut homes, rest): (Vec<Var>, Vec<Var>) = std::mem::take(&mut d.locals).into_iter().partition(|v| home(&v.name).is_some());
    homes.sort_by_key(|v| -home(&v.name).unwrap());
    // a register has a home all the same
    let (kept, loose): (Vec<Var>, Vec<Var>) = rest.into_iter().partition(|v| v.storage == "register");
    // what has no home of its own takes the room nobody names, a word each
    let mut loose: Vec<Var> = loose.into_iter().rev().collect();
    let mut at = f - 4 * kept.len() as i64;
    let mut out = kept;
    let mut pad = 0;
    for v in homes {
        let h = home(&v.name)?;
        let z = d.cx.unit.size(&v.ty)?;
        let top = (h + z + 3) / 4 * 4;
        if top > (at + 3) / 4 * 4 {
            return None;
        }
        if top < at / 4 * 4 {
            let mut n = (at / 4 * 4 - top) / 4;
            while n > 0 && loose.last().map_or(false, |v| d.cx.unit.size(&v.ty).map_or(false, |z| z <= 4)) {
                out.extend(loose.pop());
                n -= 1;
            }
            if n == 0 {
                at = h;
                out.push(v);
                continue;
            }
            let name = (pad..).map(|k| format!("pad{k}")).find(|x| !d.cx.vars.contains_key(x) && !used.contains(x))?;
            pad += 1;
            let ty = if n == 1 { Ty::of("s32") } else { Ty { dims: vec![n], ..Ty::of("s32") } };
            d.cx.vars.insert(name.clone(), ty.clone());
            out.push(Var { ty, name, init: None, storage: String::new() });
        }
        at = h;
        out.push(v);
    }
    out.extend(loose);
    d.locals = out;
    Some(())
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let (name, asm): (String, String) = (name.iter().collect(), asm.iter().collect());
    let Some(f) = frame(&asm).filter(|f| all_at_home(&asm, *f)) else { return vec![] };
    let Some(d) = load_up_to(source, header, &name, 60000) else { return vec![] };
    if d.locals.iter().filter(|v| home(&v.name).is_some()).count() < 3 || d.locals.iter().any(|v| v.init.is_some()) {
        return vec![];
    }
    let Some(mut d) = load_up_to(source, header, &name, 60000) else { return vec![] };
    d.cx.little = false;
    // (reading a function takes the word off)
    let mut registers = BTreeSet::new();
    each(&d.func.body, &mut |s| if let S::Decl(v) = s { registers.extend(v.iter().filter(|v| v.storage == "register").map(|v| v.name.clone())); });
    d.locals.iter_mut().filter(|v| registers.contains(&v.name)).for_each(|v| v.storage = "register".into());
    one_name(&mut d);
    cell_bytes(&mut d);
    byte_reads(&mut d, &asm);
    say_bytes(&mut d.body, &d.cx, &immediates(&asm));
    d.body = structure(plain_loops(std::mem::take(&mut d.body)));
    idle_casts(&mut d, &asm);
    lost_steps(&mut d.body);
    switch_values(&mut d, &asm, f);
    byte_pointers(&mut d);
    never_set(&mut d);
    sums_compared(&mut d, &asm);
    early_returns(&mut d, &asm);
    arms_that_fall(&mut d.body);
    let mut over = too_often(&d, &asm);
    exits_twice(&mut d.body, &mut over);
    arms_twice(&mut d.body, &mut over);
    fold_temporaries(&mut d);
    if frame_records(&mut d, f).is_none() || by_home(&mut d, f).is_none() {
        return vec![];
    }
    memory_steps(&mut d.body, &d.cx);
    counted_loops(&mut d.body);
    d.body = write_loops(std::mem::take(&mut d.body), &d.cx, None);
    as_addressed(&mut d, &asm);
    as_loaded(&mut d, &asm);
    packed_stores(&mut d.body, &d.cx);
    compounds(&mut d.body, &d.cx);
    let given = global_arrays(source, &mut d, &asm);
    // (the declarations above the function changed length)
    let moved = given.len() - source.len();
    d.func.start += moved;
    d.func.end += moved;
    let t = whole(&given, &mut d);
    if t == source { vec![] } else { vec![(cs("frame_homes_draft"), t)] }
}

/// The function printed with its pads, which nothing reads.
fn whole(source: &[char], d: &mut Draft) -> Text {
    let mut body = String::new();
    for v in &d.locals {
        print(&[S::Decl(vec![v.clone()])], 1, &mut body);
    }
    body.push('\n');
    d.locals.clear();
    let t: String = render(source, d).into_iter().collect();
    // below the function's own line
    let f = &d.func;
    let at = t.find(&format!("{}(", f.ret.declare(&f.name))).map_or(0, |k| k);
    let open = t[at..].find("{\n").map_or(t.len(), |k| at + k + 2);
    let mut s = t[..open].to_string();
    s += &body;
    s += &t[open..];
    s.chars().collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "frame_homes_draft.variants" => {
            let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(c: &str, asm: &str) -> Vec<String> {
        variants(&cs(c), &cs("f"), &cs("typedef unsigned char u8;\ntypedef signed char s8;\ntypedef short s16;\ntypedef unsigned short u16;\ntypedef int s32;\ntypedef unsigned int u32;\ntypedef float f32;\n"), &cs(asm)).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    const ASM: &str = "glabel f\n    addiu $sp, $sp, -0x60\n    sw $a0, 0x60($sp)\n    lw $t6, 0x60($sp)\n    lw $t7, 0x60($sp)\n";

    #[test]
    fn homes_records_and_a_pad() {
        let c = "void clear(void *, s32);\nvoid f(s32 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s16 sp30;\n    s32 sp2C;\n    s32 sp28;\n    s32 temp_t6;\n    temp_t6 = *arg0;\n    sp4C = temp_t6;\n    clear(&sp28 + 0xA, 4);\n    sp28 = 1;\n    sp2C = 2;\n    sp30 = 3;\n    clear(&sp28, sp4C);\n    sp50 = 0;\n    do {\n        clear(arg0, sp50);\n        sp50 = sp50 + 1;\n    } while (sp50 < 4);\n}\n";
        let v = run(c, ASM);
        assert_eq!(v.len(), 1);
        let t = &v[0];
        assert!(!t.contains("temp_t6"), "{t}");
        assert!(t.contains("s32 unk0;\n    s32 unk4;\n    s16 unk8;\n    u8 unkA[4];"), "{t}");
        assert!(t.contains("clear(sp28.unkA, 4)") && t.contains("sp28.unk4 = 2"), "{t}");
        assert!(t.contains("for (sp50 = 0; sp50 < 4; sp50++)"), "{t}");
        // from the top of the frame down, with the words nobody names
        let at = |x: &str| t.find(x).unwrap_or_else(|| panic!("{x}: {t}"));
        assert!(at("pad0[3]") < at("s32 sp50;") && at("s32 sp50;") < at("s32 sp4C;") && at("s32 sp4C;") < at("pad1[") && at("pad1[") < at("Frame_sp28 sp28;"), "{t}");
    }

    #[test]
    fn only_a_frame_with_its_arguments_at_home() {
        let c = "void f(s32 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s32 sp48;\n    sp50 = *arg0;\n    sp4C = sp50;\n    sp48 = sp4C;\n    *arg0 = sp48;\n}\n";
        assert!(run(c, "glabel f\n    addiu $sp, $sp, -0x60\n    lw $t6, 0($a0)\n").is_empty());
        assert!(run(c, "glabel f\n    lw $t6, 0($a0)\n").is_empty());
        assert_eq!(run(c, ASM).len(), 1);
    }

    #[test]
    fn a_temporary_stays_where_its_value_changes() {
        let c = "void f(s32 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s32 sp48;\n    s32 temp_t6;\n    temp_t6 = *arg0;\n    *arg0 = 5;\n    sp50 = temp_t6;\n    sp4C = sp50;\n    sp48 = sp4C;\n    *arg0 = sp48;\n}\n";
        let v = run(c, ASM);
        assert!(v[0].contains("temp_t6 = *arg0;") && v[0].contains("sp50 = temp_t6;"), "{}", v[0]);
    }

    #[test]
    fn a_switch_whose_value_is_kept() {
        let c = "void go(s32);\nvoid f(u8 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s32 sp48;\n    s32 temp_t6;\n    sp50 = 1;\n    sp4C = 2;\n    sp48 = 3;\n    temp_t6 = arg0[3] & 0xF;\n    if (temp_t6 != 0xC) {\n        if (temp_t6 == 0xD) {\n            go(sp50);\n        }\n    } else {\n        go(sp4C + sp48);\n    }\n}\n";
        let asm = format!("{ASM}    or $s1, $t6, $zero\n    jal go\n    jal go\n");
        let v = run(c, &asm);
        assert!(v[0].contains("switch (") && v[0].find("case 0xD") < v[0].find("case 0xC"), "{}", v[0]);
        assert!(!run(c, ASM)[0].contains("switch"));
    }

    #[test]
    fn a_global_reached_by_its_address_is_an_array() {
        let c = "extern s32 D_1;\nextern s32 D_2;\nvoid f(s32 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s32 sp48;\n    sp50 = *arg0;\n    sp4C = sp50;\n    sp48 = sp4C;\n    D_1 = sp48;\n    D_2 = sp48;\n}\n";
        let asm = format!("{ASM}    lui $t0, %hi(D_1)\n    addiu $t0, $t0, %lo(D_1)\n    sw $t1, 0x0($t0)\n    lui $at, %hi(D_2)\n    sw $t1, %lo(D_2)($at)\n");
        let t = &run(c, &asm)[0];
        assert!(t.contains("extern s32 D_1[];") && t.contains("D_1[0] = sp48;") && t.contains("extern s32 D_2;") && t.contains("D_2 = sp48;"), "{t}");
    }

    #[test]
    fn a_jump_out_that_was_written_twice() {
        let c = "s32 ask(s32);\nvoid drop(s32);\nvoid f(s32 *arg0) {\n    s32 sp50;\n    s32 sp4C;\n    s32 sp48;\n    sp4C = 1;\n    sp48 = 2;\n    sp50 = 0;\n    do {\n        if (ask(sp50) != 0) {\n            drop(sp4C);\n            return;\n        }\n        sp50 = sp50 + 1;\n    } while (sp50 < 4);\n    drop(sp4C);\n    return;\n}\n";
        let once = format!("{ASM}    jal ask\n    jal drop\n");
        let twice = format!("{once}    jal drop\n");
        assert_eq!(run(c, &once)[0].matches("drop(sp4C)").count(), 1);
        assert_eq!(run(c, &twice)[0].matches("drop(sp4C)").count(), 2);
        // under a name the target has not, nothing says that there is one too many
        let renamed = c.replace("drop", "leave").replace("ask", "test");
        assert_eq!(run(&renamed, &twice)[0].matches("leave(sp4C)").count(), 2);
        assert_eq!(run(&renamed, &once)[0].matches("leave(sp4C)").count(), 2);
    }
}
