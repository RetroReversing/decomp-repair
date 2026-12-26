//! masked_counters_plain: word counters a draft masks at every read are the `u16` they were, and their loops `for`s.
//!
//! ```text
//! hi = W - 1; if (x + r < hi) hi = x + r; b = hi;        b = W - 1 <= x + r ? W - 1 : x + r;
//! i = lo; k = i & 0xFFFF;                                for (i = lo; i <= b; i++) { f(i); }
//! if ((b & 0xFFFF) >= k) {                          ->
//!     do { f(k); i += 1; k = i & 0xFFFF; } while ((b & 0xFFFF) >= k);
//! }
//! ```
//!
//! m2c has no narrow registers: a `u16` counter is a word masked at each use, with the masked value in a local of its own.
//! One counter made narrow alone scores worse than the draft (its bound, its copy and the turned loop's two tests still
//! are words), so everything goes in one child: copies of a value back to the value, the locals only ever read by their
//! low half as `u16`, a clamp as one conditional, and the loops. Each step is kept only where the function still does the
//! same on made-up memories (`typed_record_loops::Checked`).
//!
//! Why no rule: which locals are narrow is a question about each of their reads, through each other, in nested loops.
use super::c_tree::{asg, bin, bodies_mut, each, each_expr, id, map_body, map_kids, uses, walk, Ty, E, S};
use super::draft_tree::{load_plain, render, Draft};
use super::loop_tree::{addressed, frame_members, kept, pure};
use super::typed_record_loops::Checked;
use super::{cs, RustRepairMeta};
use std::collections::{BTreeMap, BTreeSet};

const FAMILY: &str = "masked_counters_plain";
/// The most copies tried one by one.
const COPIES: usize = 48;
/// The most locals tried under an earlier one's name.
const NAMES: usize = 32;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header", "asm"],
    order: 189,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

fn low(e: &E) -> Option<&E> {
    match e {
        E::Bin("&", a, m) if matches!(**m, E::Num(0xFFFF, _)) => Some(a),
        _ => None,
    }
}

/// Masks of masks, masked constants, casts of a masked value to a word, and `(a ^ b) == 0`, written plainly.
fn tidy(e: E) -> E {
    let word = |t: &Ty| t.ptr == 0 && matches!(t.base.as_str(), "u32" | "s32");
    match map_kids(e, &mut tidy) {
        E::Bin("&", a, m) if matches!(*m, E::Num(0xFFFF, _)) => match *a {
            E::Num(v, _) => E::Num(v & 0xFFFF, (v & 0xFFFF).to_string()),
            a if low(&a).is_some() => a,
            a => E::Bin("&", Box::new(a), m),
        },
        E::Cast(t, a) if word(&t) && low(&a).is_some() => *a,
        E::Bin(op @ ("==" | "!="), a, z) if matches!(*z, E::Num(0, _)) => match *a {
            E::Bin("^", x, y) => E::Bin(op, x, y),
            a => E::Bin(op, Box::new(a), z),
        },
        E::Bin("&", a, b) if truth(&a) && truth(&b) => E::Bin("&&", a, b),
        e => e,
    }
}

fn truth(e: &E) -> bool {
    matches!(e, E::Bin("==" | "!=" | "<" | ">" | "<=" | ">=" | "&&" | "||", ..) | E::Un("!", _))
}

fn set(s: &S) -> Option<(&str, &E)> {
    match s {
        S::Expr(E::Asg("=", a, v)) => match &**a {
            E::Id(n) => Some((n, v)),
            _ => None,
        },
        _ => None,
    }
}

/// What each local is set to, or nothing for one that is stepped or has its address taken.
fn sets(d: &Draft) -> BTreeMap<String, Option<Vec<E>>> {
    let fixed = kept(&d.body, &d.cx);
    let mut out: BTreeMap<String, Option<Vec<E>>> = d.locals.iter().map(|v| (v.name.clone(), Some(vec![]))).collect();
    each_expr(&d.body, &mut |e| match e {
        E::Asg(op, a, v) => {
            if let E::Id(n) = &**a {
                if let Some(at) = out.get_mut(n) {
                    if let (Some(list), "=") = (at.as_mut(), *op) {
                        list.push((**v).clone());
                    } else {
                        *at = None;
                    }
                }
            }
        }
        E::Un("++" | "--", a) | E::Post(_, a) => {
            if let E::Id(n) = &**a {
                out.insert(n.clone(), None);
            }
        }
        _ => {}
    });
    for n in &fixed {
        out.insert(n.clone(), None);
    }
    out
}

fn dropped(list: &mut Vec<S>, n: &str) {
    list.retain(|s| set(s).map_or(true, |s| s.0 != n));
    list.iter_mut().for_each(|s| bodies_mut(s).into_iter().for_each(|b| dropped(b, n)));
}

fn replaced(e: E, n: &str, by: &E) -> E {
    match e {
        E::Id(x) if x == n => by.clone(),
        e => map_kids(e, &mut |k| replaced(k, n, by)),
    }
}

/// The locals that hold one value of other locals wherever they are set, and that value.
fn copies(d: &Draft) -> Vec<(String, E)> {
    let mut out = vec![];
    for (n, values) in sets(d) {
        let Some(values) = values else { continue };
        let Some(value) = values.iter().find(|v| !matches!(v, E::Num(..))) else { continue };
        let mut plain = pure(value) && !uses(value, &n);
        walk(value, &mut |e| plain &= matches!(e, E::Num(..) | E::Bin(..)) || matches!(e, E::Id(x) if d.cx.is_local(x)));
        // a parameter's low half is worked out once, on entry
        plain &= !matches!(low(value), Some(E::Id(x)) if d.func.params.iter().any(|p| p.name == *x));
        // a constant beside it is the value its source starts at
        if plain && values.iter().all(|v| v == value || matches!((v, low(value)), (E::Num(..), Some(_)))) {
            out.push((n, value.clone()));
        }
    }
    out
}

/// Locals nothing reads.
fn unread(d: &mut Draft) {
    loop {
        let mut read: BTreeSet<String> = addressed(&d.body).into_iter().chain(frame_members(&d.body)).collect();
        fn go(e: &E, read: &mut BTreeSet<String>, top: bool) {
            match e {
                E::Asg("=", a, v) if top && matches!(**a, E::Id(_)) => go(v, read, false),
                E::Id(n) => _ = read.insert(n.clone()),
                e => super::c_tree::kids(e).into_iter().for_each(|k| go(k, read, false)),
            }
        }
        each(&d.body, &mut |s| super::c_tree::own(s).into_iter().for_each(|e| go(e, &mut read, matches!(s, S::Expr(_)))));
        let gone: Vec<String> = sets(d).into_iter().filter(|(n, v)| !read.contains(n) && v.as_ref().is_some_and(|v| !v.is_empty() && v.iter().all(pure))).map(|x| x.0).collect();
        if gone.is_empty() {
            return;
        }
        gone.iter().for_each(|n| dropped(&mut d.body, n));
    }
}

/// The word locals only the low half of which is ever read.
fn halves(d: &Draft) -> BTreeSet<String> {
    let fixed = kept(&d.body, &d.cx);
    let word = |t: &Ty| t.ptr == 0 && t.dims.is_empty() && matches!(t.base.as_str(), "s32" | "u32") && !t.quals.contains("volatile");
    let mut out: BTreeSet<String> = d.locals.iter().filter(|v| word(&v.ty) && v.storage.is_empty() && !fixed.contains(&v.name)).map(|v| v.name.clone()).collect();
    // at least one read must say so
    let mut said: BTreeSet<String> = BTreeSet::new();
    each_expr(&d.body, &mut |e| if let Some(E::Id(n)) = low(e) {
        said.insert(n.clone());
    });
    // or it is a clamp, which is only ever as wide as what it is a bound for
    each_expr(&d.body, &mut |e| if let E::Asg("=", a, v) = e {
        if let (E::Id(n), E::Tern(..)) = (&**a, &**v) {
            said.insert(n.clone());
        }
    });
    out.retain(|n| said.contains(n));
    loop {
        let mut whole: BTreeSet<String> = BTreeSet::new();
        // `half`: only the low half of the value of `e` matters
        fn go(e: &E, half: bool, top: bool, out: &BTreeSet<String>, whole: &mut BTreeSet<String>) {
            match e {
                E::Id(n) => {
                    if !half {
                        whole.insert(n.clone());
                    }
                }
                E::Bin("&", a, m) if matches!(**m, E::Num(v, _) if (0..=0xFFFF).contains(&v)) => go(a, true, false, out, whole),
                E::Bin("+" | "-" | "*" | "&" | "|" | "^", a, b) => {
                    go(a, half, false, out, whole);
                    go(b, half, false, out, whole);
                }
                E::Cast(t, a) if t.ptr == 0 && matches!(t.base.as_str(), "u16" | "s16" | "u8" | "s8") => go(a, true, false, out, whole),
                E::Asg(op, a, v) => {
                    let narrow = match &**a {
                        E::Id(n) => out.contains(n),
                        _ => false,
                    };
                    if !matches!(**a, E::Id(_)) {
                        go(a, false, false, out, whole);
                    } else if !top {
                        go(a, half, false, out, whole);
                    }
                    go(v, narrow && matches!(*op, "=" | "+=" | "-=" | "*=" | "&=" | "|=" | "^="), false, out, whole);
                }
                E::Un("++" | "--", a) | E::Post(_, a) if top && matches!(**a, E::Id(_)) => {}
                e => super::c_tree::kids(e).into_iter().for_each(|k| go(k, false, false, out, whole)),
            }
        }
        each(&d.body, &mut |s| super::c_tree::own(s).into_iter().for_each(|e| go(e, false, matches!(s, S::Expr(_)), &out, &mut whole)));
        let was = out.len();
        out.retain(|n| !whole.contains(n));
        if out.len() == was {
            return out;
        }
    }
}

/// Those locals declared `u16`, their masks gone.
fn narrowed(d: &mut Draft) {
    let names = halves(d);
    for v in d.locals.iter_mut().filter(|v| names.contains(&v.name)) {
        v.ty = Ty::of("u16");
    }
    for n in &names {
        d.cx.vars.insert(n.clone(), Ty::of("u16"));
    }
    let half: BTreeSet<String> = d.cx.vars.iter().filter(|(_, t)| **t == Ty::of("u16")).map(|v| v.0.clone()).collect();
    fn go(e: E, half: &BTreeSet<String>) -> E {
        match map_kids(e, &mut |k| go(k, half)) {
            E::Bin("&", a, m) if matches!(*m, E::Num(0xFFFF, _)) && matches!(&*a, E::Id(n) if half.contains(n)) => *a,
            E::Cast(t, a) if t.ptr == 0 && matches!(t.base.as_str(), "u32" | "s32" | "u16") && matches!(&*a, E::Id(n) if half.contains(n)) => *a,
            // set to a narrow value there is nothing to mask
            E::Asg("=", a, v) if matches!(&*a, E::Id(n) if half.contains(n)) => match *v {
                E::Bin("&", x, m) if matches!(*m, E::Num(0xFFFF, _)) => E::Asg("=", a, x),
                v => E::Asg("=", a, Box::new(v)),
            },
            e => e,
        }
    }
    map_body(&mut d.body, &mut |e| tidy(go(e, &half)));
}

fn flipped(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => ">",
        ">" => "<",
        "<=" => ">=",
        ">=" => "<=",
        "==" => "==",
        "!=" => "!=",
        _ => return None,
    })
}

fn opposite(op: &str) -> Option<&'static str> {
    Some(match op {
        "<" => ">=",
        ">" => "<=",
        "<=" => ">",
        ">=" => "<",
        _ => return None,
    })
}

/// `c = A; if (c < B) c = B;` as `c = A >= B ? A : B;` (the first value first).
fn clamps(list: &mut Vec<S>) {
    for s in list.iter_mut() {
        bodies_mut(s).into_iter().for_each(clamps);
    }
    let mut k = 0;
    while k + 1 < list.len() {
        let made = (|| {
            let (c, first) = set(&list[k])?;
            let S::If(E::Bin(op, a, b), then, other) = &list[k + 1] else { return None };
            let ([only], true) = (&then[..], other.is_empty()) else { return None };
            let (n, second) = set(only)?;
            // the test with c on its left
            let (op, than) = match (&**a, &**b) {
                (E::Id(x), t) if x == c && !uses(t, c) => (*op, t),
                (t, E::Id(x)) if x == c && !uses(t, c) => (flipped(op)?, t),
                _ => return None,
            };
            let op = opposite(op)?;
            let same = matches!((than, second), (E::Num(..), E::Num(..))) || than == second;
            (n == c && same && pure(first) && pure(second) && !uses(first, c) && !uses(second, c)).then(|| {
                asg(id(c), E::Tern(Box::new(bin(op, first.clone(), than.clone())), Box::new(first.clone()), Box::new(second.clone())))
            })
        })();
        if let Some(made) = made {
            list[k] = made;
            list.remove(k + 1);
        }
        k += 1;
    }
}

/// What a function gives back, written where it leaves: a local's constant, a jump to a last `return`, the way out of a
/// test round all the rest first.
fn leaves(body: &mut Vec<S>) {
    let label = match &body[..] {
        [.., S::Label(l), S::Return(r)] => Some((l.clone(), r.clone())),
        _ => None,
    };
    fn go(list: &mut [S], label: &Option<(String, Option<E>)>, mut known: BTreeMap<String, E>) {
        for s in list.iter_mut() {
            match s {
                S::Goto(l) if label.as_ref().is_some_and(|x| x.0 == *l) => *s = S::Return(label.as_ref().and_then(|x| x.1.clone())),
                S::Return(Some(E::Id(n))) if known.contains_key(n) => *s = S::Return(known.get(n).cloned()),
                _ => {}
            }
            if let Some((n, v)) = set(s) {
                known.remove(n);
                if matches!(v, E::Num(..)) {
                    known.insert(n.to_string(), v.clone());
                }
                continue;
            }
            let plain = matches!(s, S::If(..));
            let inner: Vec<String> = known.keys().filter(|n| names(s, n)).cloned().collect();
            for b in bodies_mut(s) {
                go(b, label, if plain { known.clone() } else { BTreeMap::new() });
            }
            // set on a way that does not leave
            let leaves = matches!(s, S::If(_, then, other) if other.is_empty() && matches!(then.last(), Some(S::Return(_))));
            if !leaves {
                inner.iter().for_each(|n| _ = known.remove(n));
            }
        }
    }
    go(body, &label, BTreeMap::new());
    if let Some((l, _)) = &label {
        let mut jumps = false;
        each(body, &mut |s| jumps |= matches!(s, S::Goto(x) if x == l));
        if !jumps {
            body.retain(|s| !matches!(s, S::Label(x) if x == l));
        }
    }
    // `if (c) { ..; return a; } return b;` as `if (!c) return b; ..; return a;`
    loop {
        let n = body.len();
        let last = matches!(&body[..], [.., S::If(_, then, other), S::Return(_)] if other.is_empty() && then.len() > 2 && matches!(then.last(), Some(S::Return(_))));
        if !last {
            return;
        }
        let (Some(out), Some(S::If(c, then, _))) = (body.pop(), body.pop()) else { return };
        debug_assert_eq!(body.len() + 2, n);
        body.push(S::If(super::c_tree::not(&c), vec![out], vec![]));
        body.extend(then);
    }
}

/// Pairs of locals a draft made of one register: `var_s0_2` and each of `var_s0`, `var_s0_3`, .. of its type before it.
fn of_one_name(d: &Draft) -> Vec<(String, Vec<String>)> {
    let split = |n: &str| match n.rsplit_once('_') {
        Some((first, tail)) if !tail.is_empty() && tail.len() < 3 && tail.bytes().all(|c| c.is_ascii_digit()) => (first.to_string(), tail.parse().unwrap_or(1)),
        _ => (n.to_string(), 1u32),
    };
    let mut all: Vec<(String, u32, &Ty, &String)> = d.locals.iter().map(|v| (split(&v.name).0, split(&v.name).1, &v.ty, &v.name)).collect();
    all.sort_by(|a, b| (&a.0, a.1).cmp(&(&b.0, b.1)));
    let before = |k: usize| all[..k].iter().filter(|x| x.0 == all[k].0 && x.2 == all[k].2).map(|x| x.3.clone()).collect::<Vec<_>>();
    (0..all.len()).map(|k| (all[k].3.clone(), before(k))).filter(|x| !x.1.is_empty()).collect()
}

/// How a loop's own local goes on at the end of its body: `i += 1;`.
fn step(s: &S, n: &str) -> Option<E> {
    match s {
        S::Expr(e @ E::Asg("+=" | "-=", a, k)) if **a == id(n) && matches!(**k, E::Num(..)) => Some(if matches!((e, &**k), (E::Asg("+=", ..), E::Num(1, _))) {
            E::Post("++", a.clone())
        } else {
            e.clone()
        }),
        S::Expr(E::Asg("=", a, v)) if **a == id(n) => match &**v {
            E::Bin("+", x, k) if **x == id(n) && matches!(**k, E::Num(1, _)) => Some(E::Post("++", a.clone())),
            E::Bin("+", x, k) if **x == id(n) && matches!(**k, E::Num(..)) => Some(E::Asg("+=", a.clone(), k.clone())),
            _ => None,
        },
        _ => None,
    }
}

/// The test with the loop's own local on its left.
fn led(c: &E, n: &str) -> Option<E> {
    let E::Bin(op, a, b) = c else { return None };
    if **a == id(n) && !uses(b, n) {
        return Some(c.clone());
    }
    (**b == id(n) && !uses(a, n)).then(|| flipped(op).map(|o| E::Bin(o, b.clone(), a.clone())))?
}

/// Whether a statement, or one in it, names a local.
fn names(s: &S, n: &str) -> bool {
    let mut any = false;
    each(std::slice::from_ref(s), &mut |s| super::c_tree::own(s).into_iter().for_each(|e| any |= uses(e, n)));
    any
}

/// `i = A; [others] if (c) { do { .. i++; } while (c); }`, or without the first test for a constant start, as `for (i = A; c; i++) { .. }`.
fn loops(list: &mut Vec<S>) -> bool {
    let mut any = false;
    for s in list.iter_mut() {
        for b in bodies_mut(s) {
            any |= loops(b);
        }
    }
    let mut k = 0;
    while k < list.len() {
        let (guard, inner) = match &list[k] {
            S::If(c, then, other) if other.is_empty() && then.len() == 1 => (Some(c), &then[0]),
            s => (None, s),
        };
        let S::Do(body, again) = inner else {
            k += 1;
            continue;
        };
        let made = (|| {
            let (last, rest) = body.split_last()?;
            let S::Expr(E::Asg(_, a, _)) = last else { return None };
            let E::Id(n) = &**a else { return None };
            let (go_on, test) = (step(last, n)?, led(again, n)?);
            let mut own = false;
            each(rest, &mut |s| own |= matches!(s, S::Continue));
            let start = (0..k).rev().take(12).take_while(|&j| set(&list[j]).is_some_and(|(m, _)| m == n) || !names(&list[j], n)).find(|&j| set(&list[j]).is_some_and(|s| s.0 == n))?;
            let from = set(&list[start])?.1.clone();
            // a start that is more than a number is worked out where it stands
            let read = !matches!(from, E::Num(..)) && !list[start + 1..k].iter().all(|s| set(s).is_some_and(|(m, _)| !uses(&from, m)));
            match guard {
                Some(c) => (led(c, n)? == test).then_some(())?,
                None => match (&from, &test) {
                    (E::Num(v, _), E::Bin(op, _, b)) => match (&**b, *op) {
                        (E::Num(w, _), "<") => (v < w).then_some(())?,
                        (E::Num(w, _), "<=") => (v <= w).then_some(())?,
                        _ => return None,
                    },
                    _ => return None,
                },
            }
            (!own && !read).then(|| (start, S::For(Some(E::Asg("=", Box::new(id(n)), Box::new(from))), Some(test), Some(go_on), rest.to_vec())))
        })();
        if let Some((start, made)) = made {
            list[k] = made;
            list.remove(start);
            any = true;
        } else {
            k += 1;
        }
    }
    any
}

/// `if (!(a && b)) { .. }` at the end of a loop's body, as `if (a && b) continue; ..`.
fn skips(list: &mut Vec<S>, inside: bool) {
    for s in list.iter_mut() {
        let turns = matches!(s, S::For(..));
        bodies_mut(s).into_iter().for_each(|b| skips(b, turns));
    }
    while let (true, Some(S::If(c, then, other))) = (inside, list.last()) {
        if !other.is_empty() || then.is_empty() {
            return;
        }
        let (test, mut rest) = match c {
            E::Un("!", x) => ((**x).clone(), then.clone()),
            E::Bin("&&", a, b) => match &**a {
                E::Un("!", x) => ((**x).clone(), vec![S::If((**b).clone(), then.clone(), vec![])]),
                _ => return,
            },
            _ => return,
        };
        list.pop();
        list.push(S::If(test, vec![S::Continue], vec![]));
        list.append(&mut rest);
    }
}

pub fn variants(source: &[char], name: &[char], header: &[char], asm: &[char]) -> Vec<(Text, Text)> {
    let name: String = name.iter().collect();
    let asm: String = asm.iter().collect();
    let Some(mut d) = load_plain(source, header, &name) else { return vec![] };
    map_body(&mut d.body, &mut tidy);
    if halves(&d).is_empty() {
        return vec![];
    }
    let start = render(source, &d);
    let Some(on) = Checked::new(&start, header, &name, &asm) else { return vec![] };
    let mut now = start;
    let mut pass = |now: &mut Text, rewrite: &dyn Fn(&mut Draft)| {
        let Some(mut d) = load_plain(now, header, &name) else { return false };
        rewrite(&mut d);
        let new = render(now, &d);
        let good = new != *now && on.agrees(&new, header, &asm);
        if good {
            *now = new;
        }
        good
    };
    pass(&mut now, &|d| unread(d));
    // the clamps first: a clamp's local is set twice, and no copy of anything
    pass(&mut now, &|d| clamps(&mut d.body));
    pass(&mut now, &|d| leaves(&mut d.body));
    let mut tried: BTreeSet<String> = BTreeSet::new();
    while tried.len() < COPIES {
        let Some(d) = load_plain(&now, header, &name) else { break };
        let Some((n, value)) = copies(&d).into_iter().find(|c| !tried.contains(&c.0)) else { break };
        pass(&mut now, &|d| {
            dropped(&mut d.body, &n);
            map_body(&mut d.body, &mut |e| tidy(replaced(e, &n, &value)));
        });
        tried.insert(n);
    }
    if !pass(&mut now, &|d| narrowed(d)) {
        return vec![];
    }
    let mut out: Vec<Text> = vec![now.clone()];
    if pass(&mut now, &|d| _ = loops(&mut d.body)) {
        out.push(now.clone());
    }
    pass(&mut now, &|d| unread(d));
    if pass(&mut now, &|d| skips(&mut d.body, false)) {
        out.push(now.clone());
    }
    let pairs = load_plain(&now, header, &name).map_or(vec![], |d| of_one_name(&d));
    let mut any = false;
    for (n, firsts) in pairs.iter().take(NAMES) {
        // (one that was joined to another is gone, and with it what would be renamed to it)
        any |= firsts.iter().any(|first| {
            let still = load_plain(&now, header, &name).is_some_and(|d| d.locals.iter().any(|v| v.name == *first));
            still && pass(&mut now, &|d| map_body(&mut d.body, &mut |e| replaced(e, n, &id(first))))
        });
    }
    if any {
        out.push(now);
    }
    out.reverse();
    out.dedup();
    out.into_iter().map(|t| (cs(FAMILY), t)).collect()
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if name != "masked_counters_plain.variants" {
        return None;
    }
    if a.len() < 4 {
        return Some("ni".into());
    }
    let v = variants(&text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]));
    Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const RING: &str = "extern s32 W;\nvoid f(u16 x, u16 r, s32 *out) {\n    s32 lo;\n    s32 hi;\n    s32 b;\n    s32 i;\n    u32 k;\n    s32 t;\n\n    lo = x - r;\n    if (lo <= 0) {\n        lo = 1;\n    }\n    t = x + r;\n    hi = W - 1;\n    if (t < hi) {\n        hi = t;\n    }\n    b = hi;\n    i = lo;\n    k = i & 0xFFFF;\n    if ((u32) (b & 0xFFFF) >= k) {\n        do {\n            if (!((k ^ x) == 0)) {\n                out[k] = 5;\n            }\n            i += 1;\n            k = i & 0xFFFF;\n        } while ((u32) (b & 0xFFFF) >= k);\n    }\n}\n";

    fn all(source: &str) -> Vec<String> {
        variants(&cs(source), &cs("f"), &[], &cs("lw $v0, 0x0($a0)\n")).into_iter().map(|v| v.1.into_iter().collect()).collect()
    }

    #[test]
    fn a_masked_counter_is_a_half_and_its_loop_a_for() {
        let out = all(RING);
        assert!(!out.is_empty());
        assert!(out[0].contains("u16 i;") && out[0].contains("u16 hi;") && !out[0].contains("0xFFFF"), "{}", out[0]);
        assert!(out[0].contains("hi = W - 1 <= x + r ? W - 1 : x + r;"), "{}", out[0]);
        assert!(out[0].contains("lo = x - r > 0 ? x - r : 1;") && out[0].contains("for (i = lo; i <= hi; i++) {"), "{}", out[0]);
        assert!(out[0].contains("if (i == x) {\n            continue;"), "{}", out[0]);
    }

    #[test]
    fn a_counter_read_whole_stays() {
        assert!(all(&RING.replace("out[k] = 5;", "out[i] = b;")).iter().all(|t| !t.contains("u16 i;")));
        assert!(all("void f(s32 *p, s32 n) {\n    s32 i;\n\n    i = n;\n    p[i] = 0;\n}\n").is_empty());
    }
}
